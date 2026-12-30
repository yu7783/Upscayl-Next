//! Jobs and their cancellation. A job goes from running to stopped and never
//! back. Each kind is stopped on its own, so they never cancel each other.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

use crate::awake::Awake;
use crate::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum JobKind {
    /// Previews of the visible region: they go first on the GPU and the Stop
    /// button does not end them.
    Preview,
    /// Everything started from the main button, stopped by `STOP`.
    #[default]
    Interactive,
    /// The job queue, stopped by `QUEUE_CANCEL`.
    Queue,
}

const KINDS: usize = 3;

thread_local! {
    /// The stops that had happened when the command of this thread was sent.
    static SENT: Cell<Option<[u64; KINDS]>> = const { Cell::new(None) };
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

type Kill = Box<dyn Fn() + Send>;
type Finish = Box<dyn FnOnce() + Send>;

pub struct JobContext {
    kind: JobKind,
    id: u64,
    stopped: AtomicBool,
    latest: Arc<[AtomicU64; KINDS]>,
    /// Processes and other things to end when the job is stopped.
    children: Mutex<Vec<(u64, Kill)>>,
    /// None once they ran: the job ended.
    callbacks: Mutex<Option<Vec<Finish>>>,
    /// None for previews and once the job ended.
    awake: Mutex<Option<Awake>>,
}

/// Keeps a child registered with its job until it is dropped.
pub struct Tracked<'a> {
    job: &'a JobContext,
    key: u64,
}

impl Drop for Tracked<'_> {
    fn drop(&mut self) {
        lock(&self.job.children).retain(|(key, _)| *key != self.key);
    }
}

impl JobContext {
    pub fn kind(&self) -> JobKind {
        self.kind
    }

    /// Different for every job of the process.
    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }

    /// `Err(Stopped)` once the job was stopped; for `?` between steps.
    pub fn check(&self) -> Result<()> {
        if self.stopped() {
            Err(Error::Stopped)
        } else {
            Ok(())
        }
    }

    /// A newer job of the same kind exists: this one must not touch the taskbar
    /// or the result view any more.
    pub fn superseded(&self) -> bool {
        self.latest[self.kind as usize].load(Ordering::SeqCst) != self.id
    }

    /// Run `kill` when the job is stopped, at once if it already is. `kill` must
    /// not call back into this job.
    pub fn track(&self, kill: impl Fn() + Send + 'static) -> Tracked<'_> {
        static KEY: AtomicU64 = AtomicU64::new(0);
        let key = KEY.fetch_add(1, Ordering::Relaxed);
        let mut children = lock(&self.children);
        if self.stopped() {
            kill();
        } else {
            children.push((key, Box::new(kill)));
        }
        Tracked { job: self, key }
    }

    /// Run `callback` once the job is done, failed or was stopped; at once if
    /// that has happened already, which a Stop from another thread can do at
    /// any time.
    pub fn on_finish(&self, callback: impl FnOnce() + Send + 'static) {
        if let Some(callbacks) = &mut *lock(&self.callbacks) {
            return callbacks.push(Box::new(callback));
        }
        callback();
    }

    fn finish(&self) {
        lock(&self.awake).take();
        let callbacks = lock(&self.callbacks).take();
        for callback in callbacks.into_iter().flatten() {
            // One failing clean up must not skip the others.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(callback));
        }
    }

    fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        let children = std::mem::take(&mut *lock(&self.children));
        for (_, kill) in children {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(kill));
        }
    }
}

/// The stops seen so far. A command that runs on another thread than the one it
/// was sent on uses it, so that a Stop sent after the command also stops the job
/// that the command has not started yet.
#[derive(Clone, Copy)]
pub(crate) struct Ticket([u64; KINDS]);

impl Ticket {
    /// Jobs that this thread starts from now on belong to the time of the ticket.
    pub(crate) fn apply(self) {
        SENT.set(Some(self.0));
    }
}

/// The longest `close` waits for stopped work.
const CLEAN_UP: Duration = Duration::from_secs(10);

#[derive(Default)]
struct State {
    stops: [u64; KINDS],
    active: Vec<Arc<JobContext>>,
    /// Every job that somebody may still be working on, stopped ones too.
    started: Vec<Weak<JobContext>>,
    next: u64,
    closed: bool,
}

#[derive(Default)]
pub struct Jobs {
    state: Mutex<State>,
    latest: Arc<[AtomicU64; KINDS]>,
}

impl Jobs {
    /// A new job, the latest of its kind. Every job must be passed to `finish`.
    pub fn start(&self, kind: JobKind) -> Arc<JobContext> {
        let mut state = lock(&self.state);
        state.next += 1;
        let late = SENT
            .get()
            .is_some_and(|sent| sent[kind as usize] < state.stops[kind as usize]);
        let stopped = state.closed || late;
        // Nobody waits for a preview.
        let awake = (!stopped && kind != JobKind::Preview).then(Awake::new);
        let job = Arc::new(JobContext {
            kind,
            id: state.next,
            stopped: AtomicBool::new(stopped),
            latest: self.latest.clone(),
            children: Mutex::default(),
            callbacks: Mutex::new(Some(Vec::new())),
            awake: Mutex::new(awake.flatten()),
        });
        self.latest[kind as usize].store(job.id, Ordering::SeqCst);
        state.started.retain(|job| job.strong_count() > 0);
        state.started.push(Arc::downgrade(&job));
        if !stopped {
            state.active.push(job.clone());
        }
        job
    }

    /// Run the clean up of a job that ended. Calling it again does nothing.
    pub fn finish(&self, job: &JobContext) {
        lock(&self.state).active.retain(|other| other.id != job.id);
        job.finish();
    }

    /// Stop every running job of this kind: mark it, kill its children and run
    /// its clean up.
    pub fn stop(&self, kind: JobKind) {
        let stopped: Vec<_> = {
            let mut state = lock(&self.state);
            state.stops[kind as usize] += 1;
            let (stopped, active) = state.active.drain(..).partition(|job| job.kind == kind);
            state.active = active;
            stopped
        };
        for job in stopped {
            job.stop();
            job.finish();
        }
    }

    pub fn has_active(&self, kind: JobKind) -> bool {
        lock(&self.state).active.iter().any(|job| job.kind == kind)
    }

    /// Stop everything and refuse new work, when the app quits. Returns when
    /// the stopped work has let go of its jobs: the program ends next, and a
    /// half written file that is not removed by then stays.
    pub fn close(&self) {
        let working = {
            let mut state = lock(&self.state);
            state.closed = true;
            std::mem::take(&mut state.started)
        };
        for kind in [JobKind::Preview, JobKind::Interactive, JobKind::Queue] {
            self.stop(kind);
        }
        let limit = Instant::now() + CLEAN_UP;
        while working.iter().any(|job| job.strong_count() > 0) && Instant::now() < limit {
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    pub(crate) fn ticket(&self) -> Ticket {
        Ticket(lock(&self.state).stops)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;

    fn counter() -> (Arc<AtomicUsize>, impl Fn() + Send + 'static) {
        let count = Arc::new(AtomicUsize::new(0));
        let other = count.clone();
        (count, move || {
            other.fetch_add(1, Ordering::SeqCst);
        })
    }

    #[test]
    fn stop_ends_only_its_kind_and_never_comes_back() {
        let jobs = Jobs::default();
        let interactive = jobs.start(JobKind::Interactive);
        let queued = jobs.start(JobKind::Queue);
        let (killed, kill) = counter();
        let (finished, finish) = counter();
        let _child = interactive.track(kill);
        interactive.on_finish(finish);
        jobs.stop(JobKind::Interactive);
        assert!(interactive.stopped() && !queued.stopped());
        assert_eq!(interactive.check(), Err(Error::Stopped));
        assert_eq!(killed.load(Ordering::SeqCst), 1);
        assert_eq!(finished.load(Ordering::SeqCst), 1);
        jobs.finish(&interactive);
        assert_eq!(finished.load(Ordering::SeqCst), 1);

        let next = jobs.start(JobKind::Interactive);
        assert!(!next.stopped() && interactive.stopped());
        assert!(interactive.superseded() && !next.superseded() && !queued.superseded());
        // A clean up that comes too late runs at once.
        let (after, finish) = counter();
        interactive.on_finish(finish);
        assert_eq!(after.load(Ordering::SeqCst), 1);
        // A child that is added to a stopped job dies at once.
        let (late, kill) = counter();
        let _child = interactive.track(kill);
        assert_eq!(late.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn the_computer_stays_awake_until_a_job_ends() {
        let jobs = Jobs::default();
        let awake = |job: &JobContext| lock(&job.awake).is_some();
        let (done, stopped) = (jobs.start(JobKind::Interactive), jobs.start(JobKind::Queue));
        assert!(awake(&done) && awake(&stopped));
        assert!(!awake(&jobs.start(JobKind::Preview)));
        jobs.finish(&done);
        assert!(!awake(&done) && awake(&stopped));
        jobs.stop(JobKind::Queue);
        assert!(!awake(&stopped));
    }

    #[test]
    fn a_child_that_ended_is_not_killed() {
        let jobs = Jobs::default();
        let job = jobs.start(JobKind::Queue);
        let (killed, kill) = counter();
        drop(job.track(kill));
        jobs.stop(JobKind::Queue);
        assert_eq!(killed.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_stop_sent_after_a_command_stops_its_job_too() {
        let jobs = Arc::new(Jobs::default());
        let ticket = jobs.ticket();
        jobs.stop(JobKind::Interactive);
        let other = jobs.clone();
        std::thread::spawn(move || {
            ticket.apply();
            assert!(other.start(JobKind::Interactive).stopped());
            assert!(!other.start(JobKind::Queue).stopped());
        })
        .join()
        .unwrap();
        assert!(!jobs.start(JobKind::Interactive).stopped());
        jobs.close();
        assert!(jobs.start(JobKind::Queue).stopped());
    }
}
