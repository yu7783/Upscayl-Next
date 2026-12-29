//! One thread per GPU. It keeps the opened GPU, the last models and the pipeline
//! cache, and takes work in the order preview, interactive, queue, one picture
//! or frame at a time, so that a preview does not wait for a whole video.

use std::collections::{HashMap, VecDeque};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, SystemTime};

use serde_json::{json, Map, Value};
use upn_engine::gpu::{default_gpu, list, Gpu, GpuInfo, GpuKind};
use upn_engine::graph::Graph;
use upn_engine::measure;
use upn_engine::ncnn::Layer;
use upn_engine::runner::{conv_shaders, Model, Tuning};
use upn_engine::upscale::Upscaler;

use crate::family::{self, Members, Mix, AUTO_ID};
use crate::jobs::{lock, JobContext, JobKind};
use crate::models::ModelSpec;
use crate::{Error, Result};

/// Models that stay loaded per GPU.
const MODELS: usize = 3;
const TUNING_FILE: &str = "tuning.json";

/// The GPUs of this computer, in the order of the GPU id setting. Asked once.
pub fn gpus() -> &'static [GpuInfo] {
    static GPUS: OnceLock<Vec<GpuInfo>> = OnceLock::new();
    GPUS.get_or_init(|| list().unwrap_or_default())
}

/// The GPUs that a setting like "", "1" or "0,1" names. Empty means the
/// fastest one.
pub fn indices(setting: &str) -> Result<Vec<usize>> {
    let invalid = || Error::failed("Error: Invalid GPU Device");
    let parts: Vec<&str> = setting.split(',').map(str::trim).collect();
    if parts.iter().all(|part| part.is_empty()) {
        return Ok(vec![default_gpu(gpus()).ok_or_else(invalid)?]);
    }
    parts
        .into_iter()
        .filter(|part| !part.is_empty())
        .map(|part| part.parse().map_err(|_| invalid()))
        .collect()
}

/// A loaded model is reused while its files are the same.
#[derive(Clone, PartialEq, Eq)]
struct Key {
    dir: PathBuf,
    name: String,
    stamp: Option<(u64, SystemTime)>,
}

fn stamp(file: &Path) -> Option<(u64, SystemTime)> {
    let meta = std::fs::metadata(file).ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

/// The weights of a model family in memory and the mixtures made from them.
struct Family {
    members: Members,
    stamps: Vec<Option<(u64, SystemTime)>>,
    core: Vec<Layer>,
    real: Option<Vec<Layer>>,
    anime: Option<Vec<Layer>>,
    /// Never more than the 15 mixtures in quarters.
    mixed: HashMap<Mix, Rc<Graph>>,
}

impl Family {
    fn stamps(members: &Members) -> Vec<Option<(u64, SystemTime)>> {
        let core = members.dir.join(format!("{}.bin", members.core));
        std::iter::once(core)
            .chain(family::files(members))
            .map(|file| stamp(&file))
            .collect()
    }

    fn load(members: &Members) -> upn_engine::Result<Family> {
        let layers = |name: &String| upn_engine::ncnn::load(&members.dir, name);
        Ok(Family {
            stamps: Family::stamps(members),
            core: layers(&members.core)?,
            real: members.real.as_ref().map(layers).transpose()?,
            anime: members.anime.as_ref().map(layers).transpose()?,
            members: members.clone(),
            mixed: HashMap::new(),
        })
    }

    fn graph(&mut self, mix: Mix) -> Result<Rc<Graph>> {
        if let Some(graph) = self.mixed.get(&mix) {
            return Ok(graph.clone());
        }
        let layers = family::mix(&self.core, self.real.as_deref(), self.anime.as_deref(), mix)?;
        let graph = Rc::new(Graph::new(&layers)?);
        self.mixed.insert(mix, graph.clone());
        Ok(graph)
    }
}

/// What the GPU thread keeps between pieces of work.
pub(crate) struct State {
    index: usize,
    data: PathBuf,
    tune: bool,
    gpu: Option<(Gpu, Tuning)>,
    /// The latest last, with the mixture that its weights hold.
    models: Vec<(Key, Upscaler, Mix)>,
    family: Option<Family>,
    /// The job whose work ended in a GPU failure, and that failure. The rest of
    /// the job fails too; the next job opens the GPU again.
    failed: Option<(u64, Error)>,
    /// The device was reset or stopped answering: nothing more goes to it.
    broken: bool,
}

impl State {
    fn new(index: usize, data: PathBuf, tune: bool) -> State {
        State {
            index,
            data,
            tune,
            gpu: None,
            models: Vec::new(),
            family: None,
            failed: None,
            broken: false,
        }
    }

    /// Take over a result of the engine, noting a failure of the device.
    pub(crate) fn note<T>(&mut self, result: upn_engine::Result<T>) -> Result<T> {
        result.map_err(|error| {
            self.broken |= error.is_gpu_failure();
            error.into()
        })
    }

    fn open(&mut self) -> Result<(Gpu, Tuning)> {
        if let Some((gpu, tuning)) = &self.gpu {
            return Ok((gpu.clone(), *tuning));
        }
        std::fs::create_dir_all(&self.data)?;
        let cache = self.data.join(format!("pipeline-cache-{}.bin", self.index));
        let gpu = self.note(Gpu::open_cached(self.index, &cache))?;
        let measured = tuning(&gpu, &self.data, self.tune);
        let tuning = self.note(measured)?;
        self.gpu = Some((gpu.clone(), tuning));
        Ok((gpu, tuning))
    }

    /// The upscaler of a model, loaded if needed.
    pub(crate) fn upscaler(&mut self, model: &ModelSpec) -> Result<&mut Upscaler> {
        let name = model.ncnn_name().to_string();
        let file = model.dir.join(format!("{name}.bin"));
        let key = Key {
            dir: model.dir.clone(),
            stamp: stamp(&file),
            name,
        };
        let found = self.models.iter().position(|(other, ..)| *other == key);
        let entry = match found {
            Some(at) => self.models.remove(at),
            None => {
                let layers = self.note(upn_engine::ncnn::load(&key.dir, &key.name))?;
                let graph = self.note(Graph::new(&layers))?;
                if self.models.len() >= MODELS {
                    self.models.remove(0);
                }
                let (gpu, tuning) = self.open()?;
                let loaded: Rc<Model> = self.note(Model::new(&gpu, graph, tuning))?;
                (key, Upscaler::new(&gpu, loaded), Mix::default())
            }
        };
        self.models.push(entry);
        let last = self.models.len() - 1;
        Ok(&mut self.models[last].1)
    }

    /// The upscaler of the automatic mixture: one loaded model whose weights
    /// are written over when the mixture changes, which costs about a
    /// millisecond instead of a new model and its plans.
    pub(crate) fn mixture(&mut self, members: &Members, mix: Mix) -> Result<&mut Upscaler> {
        let current = self.family.as_ref().is_some_and(|family| {
            family.members == *members && family.stamps == Family::stamps(members)
        });
        if !current {
            self.models.retain(|(key, ..)| key.name != AUTO_ID);
            self.family = None;
            self.family = Some(self.note(Family::load(members))?);
        }
        let key = Key {
            dir: members.dir.clone(),
            name: AUTO_ID.to_string(),
            stamp: None,
        };
        let found = self.models.iter().position(|(other, ..)| *other == key);
        let entry = match found {
            Some(at) => self.models.remove(at),
            None => {
                let graph = self.family_graph(Mix::default())?;
                if self.models.len() >= MODELS {
                    self.models.remove(0);
                }
                let (gpu, tuning) = self.open()?;
                let graph = Graph::clone(&graph);
                let loaded: Rc<Model> = self.note(Model::new(&gpu, graph, tuning))?;
                (key, Upscaler::new(&gpu, loaded), Mix::default())
            }
        };
        self.models.push(entry);
        let last = self.models.len() - 1;
        if self.models[last].2 != mix {
            let graph = self.family_graph(mix)?;
            let done = self.models[last].1.set_weights(&graph);
            self.note(done)?;
            self.models[last].2 = mix;
        }
        Ok(&mut self.models[last].1)
    }

    fn family_graph(&mut self, mix: Mix) -> Result<Rc<Graph>> {
        match &mut self.family {
            Some(family) => family.graph(mix),
            None => Err(Error::failed("The model family is not loaded.")),
        }
    }

    /// Free the work buffers of all other models, which stay loaded. Each
    /// model of a mixture would else keep its own, several GB together.
    pub(crate) fn release_others(&mut self, model: &ModelSpec) {
        let name = model.ncnn_name();
        for (key, upscaler, _) in &mut self.models {
            if key.dir != model.dir || key.name != name {
                upscaler.release();
            }
        }
    }

    /// The loaded models, the latest last, and whether each holds work buffers.
    pub(crate) fn allocated(&self) -> Vec<(String, bool)> {
        self.models
            .iter()
            .map(|(key, upscaler, _)| (key.name.clone(), upscaler.allocated()))
            .collect()
    }

    /// Free the other models, after the GPU ran out of memory.
    pub(crate) fn keep_only_last(&mut self) -> bool {
        let others = self.models.len().saturating_sub(1);
        self.models.drain(..others);
        others > 0
    }

    fn close(&mut self) {
        self.models.clear();
        self.gpu = None;
        self.broken = false;
    }
}

/// The best way to run convolutions on this GPU and driver, measured once and
/// saved. While it is measured the file says so, so that a driver that crashes
/// on a shader is not asked again.
fn tuning(gpu: &Gpu, data: &Path, measure_it: bool) -> upn_engine::Result<Tuning> {
    let path = data.join(TUNING_FILE);
    let mut all: Map<String, Value> = std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let key = format!("{}|{}", gpu.info.name, gpu.info.driver);
    let shaders = conv_shaders();
    if let Some(saved) = all.get(&key) {
        return Ok(saved_tuning(saved, &shaders).unwrap_or_default());
    }
    if !measure_it || gpu.info.kind == GpuKind::Software {
        return Ok(Tuning::default());
    }
    let save = |all: &Map<String, Value>| {
        let _ = std::fs::write(&path, Value::Object(all.clone()).to_string());
    };
    all.insert(key.clone(), json!({"pending": true}));
    save(&all);
    // Small and short: a few dozen milliseconds per candidate.
    let layers = upn_engine::synthetic::compact(16, 2, 2);
    let found = measure::tune(gpu, &layers, [128, 128], measure::GROUPS, &mut |_, _| {});
    let best = match found {
        Ok(found) => found.into_iter().next(),
        // The mark stays: the next start takes the default.
        Err(error) if error.is_gpu_failure() => return Err(error),
        Err(_) => None,
    };
    match &best {
        Some(best) => {
            all.insert(
                key,
                json!({
                    "shader": best.shader,
                    "group": best.tuning.group,
                    "macsPerSubmit": best.tuning.macs_per_submit,
                }),
            );
        }
        None => {
            all.shift_remove(&key);
        }
    }
    save(&all);
    Ok(best.map_or_else(Tuning::default, |best| best.tuning))
}

fn saved_tuning(saved: &Value, shaders: &[(&'static str, bool)]) -> Option<Tuning> {
    let conv = shaders
        .iter()
        .position(|(name, _)| Some(*name) == saved["shader"].as_str())?;
    let side = |i: usize| u32::try_from(saved["group"][i].as_u64()?).ok();
    Some(Tuning {
        conv,
        group: [side(0)?, side(1)?],
        macs_per_submit: saved["macsPerSubmit"].as_f64().filter(|&m| m > 0.0)?,
    })
}

type Task = Box<dyn FnOnce(&mut State) + Send>;

#[derive(Default)]
struct Waiting {
    /// Preview, interactive, queue.
    tasks: Mutex<[VecDeque<Task>; 3]>,
    added: Condvar,
}

fn priority(kind: JobKind) -> usize {
    match kind {
        JobKind::Preview => 0,
        JobKind::Interactive => 1,
        JobKind::Queue => 2,
    }
}

impl Waiting {
    fn push(&self, kind: JobKind, task: Task) {
        lock(&self.tasks)[priority(kind)].push_back(task);
        self.added.notify_one();
    }

    fn pop(&self) -> Task {
        let mut tasks = lock(&self.tasks);
        loop {
            if let Some(task) = tasks.iter_mut().find_map(VecDeque::pop_front) {
                return task;
            }
            tasks = self
                .added
                .wait(tasks)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }
}

enum Message<T, P> {
    Progress(P),
    Done(Result<T>),
}

/// The GPU threads, started when first used.
pub(crate) struct Threads {
    data: PathBuf,
    tune: std::sync::atomic::AtomicBool,
    running: Mutex<HashMap<usize, Arc<Waiting>>>,
}

impl Threads {
    pub(crate) fn new(data: PathBuf) -> Threads {
        Threads {
            data,
            tune: true.into(),
            running: Mutex::default(),
        }
    }

    pub(crate) fn set_tuning(&self, on: bool) {
        self.tune.store(on, std::sync::atomic::Ordering::SeqCst);
    }

    fn waiting(&self, index: usize) -> Result<Arc<Waiting>> {
        let mut running = lock(&self.running);
        if let Some(waiting) = running.get(&index) {
            return Ok(waiting.clone());
        }
        let waiting = Arc::new(Waiting::default());
        let other = waiting.clone();
        let data = self.data.clone();
        let tune = self.tune.load(std::sync::atomic::Ordering::SeqCst);
        std::thread::Builder::new()
            .name(format!("gpu {index}"))
            .spawn(move || {
                // Made here: the types of the engine stay on their thread.
                let mut state = State::new(index, data, tune);
                loop {
                    let task = other.pop();
                    // A panic outside of the work (closing a broken device)
                    // must not end the thread: later work would wait for ever.
                    // Its caller sees the closed channel.
                    let _ = catch_unwind(AssertUnwindSafe(|| task(&mut state)));
                }
            })?;
        running.insert(index, waiting.clone());
        Ok(waiting)
    }

    /// Run `work` on the thread of the GPU and wait for it. `work` reports what
    /// it has to say through its second argument, which returns false when the
    /// job was stopped; `progress` gets it on the calling thread.
    pub(crate) fn run<T: Send + 'static, P: Send + 'static>(
        &self,
        index: usize,
        job: &Arc<JobContext>,
        work: impl FnOnce(&mut State, &mut dyn FnMut(P) -> bool) -> Result<T> + Send + 'static,
        progress: &mut dyn FnMut(P),
    ) -> Result<T> {
        job.check()?;
        let (send, receive) = channel();
        let owner = job.clone();
        let task = move |state: &mut State| {
            let result = owner.check().and_then(|()| {
                if let Some((id, error)) = &state.failed {
                    if *id == owner.id() {
                        return Err(error.clone());
                    }
                }
                let mut report = |value: P| {
                    let _ = send.send(Message::Progress(value));
                    !owner.stopped()
                };
                let done = catch_unwind(AssertUnwindSafe(|| work(state, &mut report)));
                done.unwrap_or_else(|_| {
                    state.close();
                    Err(Error::failed("The upscaler failed unexpectedly."))
                })
            });
            // After a reset or a timeout nothing more goes to this device.
            if state.broken {
                state.close();
                if let Err(error) = &result {
                    state.failed = Some((owner.id(), error.clone()));
                }
            }
            let _ = send.send(Message::Done(result));
        };
        self.waiting(index)?.push(job.kind(), Box::new(task));
        loop {
            match receive.recv_timeout(Duration::from_millis(50)) {
                Ok(Message::Progress(value)) => progress(value),
                Ok(Message::Done(result)) => {
                    job.check()?;
                    return result;
                }
                // The work may still wait behind other work.
                Err(RecvTimeoutError::Timeout) => job.check()?,
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(Error::failed("The upscaler failed unexpectedly."))
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::Jobs;

    #[test]
    fn a_preview_goes_before_interactive_work_and_that_before_the_queue() {
        let waiting = Arc::new(Waiting::default());
        let order = Arc::new(Mutex::new(Vec::new()));
        for kind in [JobKind::Queue, JobKind::Interactive, JobKind::Preview] {
            let order = order.clone();
            waiting.push(kind, Box::new(move |_| lock(&order).push(kind)));
        }
        let mut state = State::new(0, PathBuf::new(), false);
        for _ in 0..3 {
            (waiting.pop())(&mut state);
        }
        let expected = [JobKind::Preview, JobKind::Interactive, JobKind::Queue];
        assert_eq!(*lock(&order), expected);
    }

    #[test]
    fn work_runs_on_the_thread_and_a_stop_is_reported_to_it() {
        let threads = Threads::new(PathBuf::new());
        let jobs = Arc::new(Jobs::default());
        let job = jobs.start(JobKind::Interactive);
        let mut seen = Vec::new();
        let value = threads
            .run(
                7,
                &job,
                |_, report| {
                    assert!(report(0.5));
                    Ok(std::thread::current().name().map(str::to_owned))
                },
                &mut |p: f32| seen.push(p),
            )
            .unwrap();
        assert_eq!(value.as_deref(), Some("gpu 7"));
        assert_eq!(seen, [0.5]);

        // A panic is an error and the thread lives on.
        let panicked: Result<()> = threads.run(7, &job, |_, _| panic!("test"), &mut |_: f32| {});
        assert!(matches!(panicked, Err(Error::Failed(_))));

        // Also one that gets past the work does not end the thread.
        let waiting = threads.waiting(7).unwrap();
        waiting.push(JobKind::Interactive, Box::new(|_| panic!("outside")));
        let after = threads.run(7, &job, |_, _| Ok(1), &mut |_: f32| {});
        assert_eq!(after, Ok(1));

        let other = jobs.clone();
        let stopped: Result<()> = threads.run(
            7,
            &job,
            move |_, report| {
                other.stop(JobKind::Interactive);
                assert!(!report(0.1));
                Ok(())
            },
            &mut |_: f32| {},
        );
        assert_eq!(stopped, Err(Error::Stopped));
    }

    #[test]
    fn gpu_settings() {
        assert_eq!(indices("1").unwrap(), [1]);
        assert_eq!(indices("0, 1").unwrap(), [0, 1]);
        for bad in ["-1", "a"] {
            assert!(indices(bad)
                .unwrap_err()
                .to_string()
                .contains("Invalid GPU"));
        }
    }

    #[test]
    fn saved_tunings_are_read_by_shader_name() {
        let shaders = conv_shaders();
        let saved = json!({"shader": shaders[0].0, "group": [8, 4], "macsPerSubmit": 1e9});
        let tuning = saved_tuning(&saved, &shaders).unwrap();
        assert_eq!((tuning.conv, tuning.group), (0, [8, 4]));
        assert_eq!(saved_tuning(&json!({"pending": true}), &shaders), None);
    }
}
