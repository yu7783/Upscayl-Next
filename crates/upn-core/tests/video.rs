//! Video jobs with a real FFmpeg (skipped without one) on tiny pictures. The
//! model is a thin stand-in for the bundled one, so that they run quickly also
//! without a GPU; what the real model computes is tested in upn-engine.

use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

use serde_json::{json, Value};
use upn_core::channels;
use upn_core::effort::{Effort, ANIME_VIDEO_ID, DRAWN_SCENE};
use upn_core::fallback::Tools;
use upn_core::jobs::JobKind;
use upn_core::process::{self, find_executable};
use upn_core::testing::{self, Call, RecordingHost, TempFolder};
use upn_core::types::{VideoDoneInfo, VideoUpscaylPayload};
use upn_core::video::upscale_video;
use upn_core::App;

/// Tests run side by side, each with its own app; only the one that sets an
/// environment variable runs alone.
static ENVIRONMENT: RwLock<()> = RwLock::new(());

#[allow(dead_code)] // Held, not read.
enum Turn {
    Shared(RwLockReadGuard<'static, ()>),
    Alone(RwLockWriteGuard<'static, ()>),
}

struct Setup {
    app: Arc<App>,
    host: Arc<RecordingHost>,
    folder: TempFolder,
    /// Holds `resources/models`, apart from `folder`, whose files tests count.
    resources: TempFolder,
    ffmpeg: PathBuf,
    ffprobe: PathBuf,
    _turn: Turn,
}

fn setup(name: &str) -> Option<Setup> {
    let turn = ENVIRONMENT.read().unwrap_or_else(PoisonError::into_inner);
    setup_with(name, Turn::Shared(turn))
}

fn setup_with(name: &str, turn: Turn) -> Option<Setup> {
    let (Some(ffmpeg), Some(ffprobe)) = (find_executable("ffmpeg"), find_executable("ffprobe"))
    else {
        eprintln!("skipped: no FFmpeg");
        return None;
    };
    let folder = TempFolder::new(name);
    let resources = TempFolder::new(&format!("{name}-resources"));
    let models = resources.path().join("resources/models");
    std::fs::create_dir_all(&models).unwrap();
    std::fs::copy(
        repository_models().join("orca-sr-x2.family.json"),
        models.join("orca-sr-x2.family.json"),
    )
    .unwrap();
    model::thin(&repository_models(), &models);
    let mut paths = testing::paths(folder.path());
    paths.resources = resources.path().join("resources");
    let host = Arc::new(RecordingHost::default());
    let app = App::new(host.clone(), paths);
    app.upscalers.set_tuning(false);
    app.upscalers.set_tools(Tools::default());
    Some(Setup {
        app,
        host,
        folder,
        resources,
        ffmpeg,
        ffprobe,
        _turn: turn,
    })
}

/// The bundled models.
fn repository_models() -> PathBuf {
    testing::paths(Path::new("")).resources.join("../models")
}

/// Models made from the core model.
mod model {
    use std::path::Path;

    use upn_core::family::CORE_ID;
    use upn_engine::ncnn::{self, Layer, LayerKind};

    /// Channels of the stand-in; the core model has 40.
    const THIN: usize = 8;

    /// The core model with fewer channels: the same layers, so the same reach of
    /// a pixel, at a small part of the work. Its correction of the enlarged
    /// picture is turned down, so that the picture stays what it was.
    pub fn thin(from: &Path, to: &Path) {
        let mut layers = ncnn::load(from, CORE_ID).unwrap();
        for layer in &mut layers {
            match &mut layer.kind {
                LayerKind::Convolution(conv) => {
                    // The last one gives the colours of 2x2 pixels.
                    let last = conv.outputs == 12;
                    let inputs = conv.inputs.min(THIN);
                    let outputs = if last { 12 } else { THIN };
                    let factor = if last { 0.1 } else { 1.0 };
                    conv.weights = conv
                        .weights
                        .chunks_exact(conv.inputs * 9)
                        .take(outputs)
                        .flat_map(|of_output| &of_output[..inputs * 9])
                        .map(|w| w * factor)
                        .collect();
                    conv.bias.truncate(outputs);
                    conv.bias.iter_mut().for_each(|b| *b *= factor);
                    (conv.inputs, conv.outputs) = (inputs, outputs);
                }
                LayerKind::PReLU(slopes) => slopes.truncate(THIN),
                _ => {}
            }
        }
        let param = std::fs::read_to_string(from.join(format!("{CORE_ID}.param"))).unwrap();
        let param = param
            .replace("0=40", "0=8")
            .replace("6=1080", "6=216")
            .replace("6=14400", "6=576")
            .replace("6=4320", "6=864");
        std::fs::write(to.join(format!("{CORE_ID}.param")), param).unwrap();
        save(&layers, to, CORE_ID);
    }

    /// The core model of `folder` with `shift` added to the colour `channel` of
    /// its result.
    pub fn tinted(folder: &Path, name: &str, channel: usize, shift: f32) {
        let mut layers = ncnn::load(folder, CORE_ID).unwrap();
        let last = layers
            .iter_mut()
            .rev()
            .find_map(|layer| match &mut layer.kind {
                LayerKind::Convolution(conv) => Some(conv),
                _ => None,
            })
            .unwrap();
        last.bias[channel * 4..][..4]
            .iter_mut()
            .for_each(|b| *b += shift);
        save(&layers, folder, name);
        std::fs::copy(
            folder.join(format!("{CORE_ID}.param")),
            folder.join(format!("{name}.param")),
        )
        .unwrap();
    }

    fn save(layers: &[Layer], folder: &Path, name: &str) {
        let mut bin = Vec::new();
        for layer in layers {
            let values: Vec<f32> = match &layer.kind {
                LayerKind::Convolution(conv) => {
                    bin.extend([0; 4]);
                    conv.weights.iter().chain(&conv.bias).copied().collect()
                }
                LayerKind::PReLU(slopes) => slopes.clone(),
                _ => continue,
            };
            bin.extend(values.iter().flat_map(|v| v.to_le_bytes()));
        }
        std::fs::write(folder.join(format!("{name}.bin")), bin).unwrap();
    }
}

fn output_of(program: &Path, args: &[&str]) -> Vec<u8> {
    let mut command = process::command(program);
    command.args(args);
    let result = process::run(command, std::time::Duration::from_secs(60), None).unwrap();
    assert!(result.status.success(), "{}", result.stderr_text());
    result.stdout
}

impl Setup {
    fn path(&self, name: &str) -> String {
        self.folder.path().join(name).to_str().unwrap().to_string()
    }

    /// A moving picture with a tone, `frames` at 25 per second.
    fn clip(&self, name: &str, frames: u32) -> String {
        let path = self.path(name);
        let video = format!("testsrc2=s=96x64:r=25:d={}", f64::from(frames) / 25.0);
        let audio = format!("sine=d={}", f64::from(frames) / 25.0);
        output_of(
            &self.ffmpeg,
            &[
                "-v", "error", "-y", "-f", "lavfi", "-i", &video, "-f", "lavfi", "-i", &audio,
                "-c:v", "mpeg4", "-q:v", "3", "-c:a", "aac", &path,
            ],
        );
        path
    }

    fn payload(&self, input: &str) -> VideoUpscaylPayload {
        VideoUpscaylPayload {
            video_path: input.into(),
            output_path: self.folder.path().to_str().unwrap().into(),
            model: "orca-sr-core-x2".into(),
            scale: 2,
            video_codec: "vp9".into(),
            video_container: "mkv".into(),
            video_quality: "lossless".into(),
            use_hardware_encoding: false,
            ..Default::default()
        }
    }

    /// Run a job and stop it once `stop_at` frames are through.
    fn run(
        &self,
        payload: &VideoUpscaylPayload,
        stop_at: Option<u64>,
    ) -> (Option<VideoDoneInfo>, String, Vec<String>) {
        let job = self.app.jobs.start(JobKind::Queue);
        let mut session = String::new();
        let mut warnings = Vec::new();
        let app = self.app.clone();
        let done = upscale_video(
            &self.app,
            &job,
            payload,
            &mut |info| {
                if let Some(id) = &info.session_id {
                    session.clone_from(id);
                }
                if info.stage == "upscaling"
                    && stop_at.is_some_and(|at| info.completed_frames >= at)
                {
                    app.jobs.stop(JobKind::Queue);
                }
            },
            &mut |text| warnings.push(text.to_string()),
        );
        self.app.jobs.finish(&job);
        (done.unwrap(), session, warnings)
    }

    /// A checksum of every decoded frame.
    fn frames(&self, file: &str) -> Vec<String> {
        let text = output_of(
            &self.ffmpeg,
            &[
                "-v",
                "error",
                "-i",
                file,
                "-map",
                "0:v:0",
                "-fps_mode",
                "passthrough",
                "-f",
                "framemd5",
                "-",
            ],
        );
        String::from_utf8_lossy(&text)
            .lines()
            .filter(|line| !line.starts_with('#'))
            .filter_map(|line| line.rsplit(' ').next().map(str::to_string))
            .collect()
    }

    fn probe(&self, file: &str, entries: &str) -> String {
        let text = output_of(
            &self.ffprobe,
            &[
                "-v",
                "error",
                "-show_entries",
                entries,
                "-of",
                "csv=p=0",
                file,
            ],
        );
        String::from_utf8_lossy(&text).trim().replace('\r', "")
    }

    fn session_folder(&self, id: &str) -> PathBuf {
        self.app.paths.data.join("video-sessions").join(id)
    }

    fn manifest(&self, id: &str) -> Value {
        let text = std::fs::read(self.session_folder(id).join("manifest.json")).unwrap();
        serde_json::from_slice(&text).unwrap()
    }

    fn resume(&self, payload: &VideoUpscaylPayload, id: &str) -> VideoUpscaylPayload {
        VideoUpscaylPayload {
            resume_session_id: Some(id.into()),
            ..payload.clone()
        }
    }
}

#[test]
fn a_stopped_job_is_resumed_exactly() {
    let Some(t) = setup("video-resume") else {
        return;
    };
    let input = t.clip("in.mp4", 400);
    let payload = t.payload(&input);
    let (whole, _, warnings) = t.run(&payload, None);
    let whole = whole.unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let expected = t.frames(&whole.output_path);
    assert_eq!((expected.len(), whole.total_frames), (400, 400));
    assert_eq!(
        t.probe(&whole.output_path, "stream=codec_type"),
        "video\naudio"
    );

    let (stopped, id, _) = t.run(&payload, Some(320));
    assert!(stopped.is_none());
    let manifest = t.manifest(&id);
    assert_eq!(manifest["version"], 3);
    let done = manifest["completedChunks"].as_array().unwrap().clone();
    assert!(done.contains(&json!(1)) && done.len() < 3, "{done:?}");
    // Only complete segments count, and nothing unfinished stays.
    for entry in std::fs::read_dir(t.session_folder(&id).join("segments")).unwrap() {
        let path = entry.unwrap().path();
        assert!(!path.to_string_lossy().contains(".part."), "{path:?}");
        assert_eq!(t.frames(path.to_str().unwrap()).len(), 150, "{path:?}");
    }
    assert_eq!(std::fs::read_dir(t.folder.path()).unwrap().count(), 3);

    // A segment whose file is lost or empty is made again; a wrong estimate of
    // the length does no harm.
    let first = t.session_folder(&id).join("segments/seg_00001.mkv");
    std::fs::write(&first, "").unwrap();
    let mut manifest = t.manifest(&id);
    manifest["totalFrames"] = json!(10);
    let file = t.session_folder(&id).join("manifest.json");
    std::fs::write(file, manifest.to_string()).unwrap();

    t.host.clear();
    let (resumed, _, warnings) = t.run(&t.resume(&payload, &id), None);
    let resumed = resumed.unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    // After a restart nobody has picked the source, which the page shows.
    let source = Call::AllowFile(resumed.input_path.clone().into());
    assert!(t.host.calls().contains(&source));
    assert_eq!(resumed.total_frames, 400);
    assert_eq!(t.frames(&resumed.output_path), expected);
    assert!(!t.session_folder(&id).exists());
}

#[test]
fn a_replaced_source_is_refused_and_another_encoder_is_not_mixed_in() {
    let Some(t) = setup("video-changed") else {
        return;
    };
    let input = t.clip("in.mp4", 320);
    let payload = t.payload(&input);
    let (_, id, _) = t.run(&payload, Some(300));
    let mut manifest = t.manifest(&id);
    manifest["usedEncoder"] = json!("h264_gone");
    let file = t.session_folder(&id).join("manifest.json");
    std::fs::write(&file, manifest.to_string()).unwrap();
    let (done, _, warnings) = t.run(&t.resume(&payload, &id), None);
    assert_eq!(done.unwrap().total_frames, 320);
    assert!(warnings[0].contains("h264_gone"), "{warnings:?}");

    let (_, id, _) = t.run(&payload, Some(300));
    t.clip("in.mp4", 100);
    let job = t.app.jobs.start(JobKind::Queue);
    let error = upscale_video(
        &t.app,
        &job,
        &t.resume(&payload, &id),
        &mut |_| {},
        &mut |_| {},
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("changed or replaced"), "{error}");
    assert!(t.session_folder(&id).exists());
}

#[test]
fn the_length_may_be_estimated_wrongly() {
    let Some(t) = setup("video-estimate") else {
        return;
    };
    // The sound is much longer than the picture, so the container says 8 s.
    // Uncompressed: see a_late_picture_stays_in_step_with_the_sound.
    let input = t.path("long-sound.mkv");
    output_of(
        &t.ffmpeg,
        &[
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=96x64:r=25:d=1",
            "-f",
            "lavfi",
            "-i",
            "sine=d=8",
            "-c:v",
            "mpeg4",
            "-c:a",
            "pcm_s16le",
            &input,
        ],
    );
    let mut payload = t.payload(&input);
    payload.resumable = false;
    let (done, _, warnings) = t.run(&payload, None);
    assert_eq!(done.unwrap().total_frames, 25);
    assert!(warnings[0].contains("Only 25 of about 20"), "{warnings:?}");
    assert!(!t.app.paths.data.join("video-sessions").exists());
}

#[test]
fn a_green_hd_clip_stays_green_and_is_tagged() {
    let Some(t) = setup("video-green") else {
        return;
    };
    let input = t.path("green.mp4");
    output_of(
        &t.ffmpeg,
        &[
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=0x00FF00:s=1280x720:r=10:d=0.3",
            "-vf",
            "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p,\
             setparams=colorspace=bt709:color_primaries=bt709:color_trc=bt709:range=tv,\
             setsar=4/3",
            "-c:v",
            "libx264",
            &input,
        ],
    );
    let mut payload = t.payload(&input);
    payload.video_codec = "h264".into();
    payload.video_container = "mp4".into();
    payload.video_quality = "high".into();
    payload.use_custom_width = true;
    payload.custom_width = Some(1918);
    let (done, _, _) = t.run(&payload, None);
    let done = done.unwrap();
    assert_eq!(done.scale_label, "1918px");
    let found = t.probe(
        &done.output_path,
        "stream=width,height,sample_aspect_ratio,color_range,color_space",
    );
    // 1918 x 1078.875, rounded down and then padded to even sides.
    assert_eq!(found, "1918,1078,4:3,tv,bt709");
    let rgb = output_of(
        &t.ffmpeg,
        &[
            "-v",
            "error",
            "-i",
            &done.output_path,
            "-frames:v",
            "1",
            "-vf",
            "scale=in_color_matrix=bt709:in_range=tv:flags=accurate_rnd+full_chroma_int,\
             format=rgb24,crop=2:2:900:500",
            "-f",
            "rawvideo",
            "pipe:1",
        ],
    );
    assert!(rgb[0] < 6 && rgb[1] > 250 && rgb[2] < 6, "{:?}", &rgb[..3]);
}

#[test]
fn interpolation_keeps_the_length_across_segments_and_trim_cuts() {
    let Some(t) = setup("video-interpolation") else {
        return;
    };
    let input = t.clip("in.mp4", 180);
    let mut payload = t.payload(&input);
    payload.frame_interpolation = 2;
    payload.interpolation_engine = "ffmpeg".into();
    let (done, _, _) = t.run(&payload, None);
    let done = done.unwrap();
    assert_eq!(done.total_frames, 360);
    assert_eq!(
        done.interpolation_engine_used.as_deref(),
        Some("ffmpeg-mci")
    );
    let frames = t.frames(&done.output_path);
    assert_eq!(frames.len(), 360);
    // New pictures in between, not the old ones twice.
    assert!(
        frames[0] != frames[1] && frames[1] != frames[2],
        "{:?}",
        &frames[..3]
    );
    assert!(done
        .output_path
        .ends_with("in_upscayl_orca-sr-core-x2_2x_2xfps.mkv"));

    // One encoder for everything.
    payload.resumable = false;
    payload.trim_start_seconds = Some(1.0);
    payload.trim_end_seconds = Some(3.0);
    let (done, _, _) = t.run(&payload, None);
    let done = done.unwrap();
    assert_eq!(t.frames(&done.output_path).len(), 100);
    assert!(
        done.output_path.ends_with("_2xfps_1s-3s.mkv"),
        "{}",
        done.output_path
    );
    assert_eq!(
        t.probe(&done.output_path, "stream=codec_type"),
        "video\naudio"
    );

    payload.frame_interpolation = 4;
    let (done, _, _) = t.run(&payload, None);
    assert_eq!(t.frames(&done.unwrap().output_path).len(), 200);
}

#[test]
fn repeated_frames_are_upscaled_once() {
    let Some(t) = setup("video-repeats") else {
        return;
    };
    let input = t.path("still.mp4");
    output_of(
        &t.ffmpeg,
        &[
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=gray:s=96x64:r=25:d=7",
            "-c:v",
            "mpeg4",
            &input,
        ],
    );
    let (done, _, _) = t.run(&t.payload(&input), None);
    let done = done.unwrap();
    assert_eq!(done.total_frames, 175);
    // All but the first frame of each of the two segments.
    assert_eq!(done.skipped_duplicate_frames, 173);
    assert_eq!(t.frames(&done.output_path).len(), 175);
}

/// The path for models that upn-engine cannot run, with scripts in place of the
/// program.
#[test]
fn pictures_through_files() {
    let Some(t) = setup("video-files") else {
        return;
    };
    let input = t.clip("in.mp4", 160);
    let models = t.folder.path().join("models");
    std::fs::create_dir_all(&models).unwrap();
    std::fs::write(
        models.join("strange-x2.param"),
        "7767517\n2 2\nInput data 0 1 data\nMystery m 1 1 data out\n",
    )
    .unwrap();
    std::fs::write(models.join("strange-x2.bin"), "").unwrap();
    let path = serde_json::to_string(models.to_str().unwrap()).unwrap();
    t.app
        .store
        .set_ui(Some("customModelsPath"), Some(&path))
        .unwrap();
    let upscayl = testing::script(
        t.folder.path(),
        "upscayl",
        "copy \"%~2\\*.png\" \"%~4\\\" >nul",
        "cp \"$2\"/*.png \"$4\"/",
    );
    t.app.upscalers.set_tools(Tools {
        upscayl_bin: Some(upscayl),
        ..Default::default()
    });
    let mut payload = t.payload(&input);
    payload.model = "strange-x2".into();
    let (done, _, _) = t.run(&payload, None);
    let done = done.unwrap();
    assert_eq!(t.frames(&done.output_path).len(), 160);
    // The program kept the size; the encoder brought it to the asked one.
    assert_eq!(
        t.probe(&done.output_path, "stream=width,height")
            .lines()
            .next(),
        Some("192,128")
    );
    // Its own error reaches the caller, and the session stays for later.
    let failing = testing::script(
        t.folder.path(),
        "failing",
        "echo Error: no luck 1>&2\r\nexit /b 1",
        "echo 'Error: no luck' >&2; exit 1",
    );
    t.app.upscalers.set_tools(Tools {
        upscayl_bin: Some(failing),
        ..Default::default()
    });
    let job = t.app.jobs.start(JobKind::Queue);
    let error = upscale_video(&t.app, &job, &payload, &mut |_| {}, &mut |_| {});
    let error = error.unwrap_err().to_string();
    assert!(error.contains("no luck"), "{error}");
    let sessions = t
        .app
        .invoke(channels::LIST_VIDEO_SESSIONS, Value::Null)
        .unwrap();
    assert_eq!(sessions.as_array().map(Vec::len), Some(1));
}

/// A program that reports success and writes nothing, and a result that cannot
/// be put together at the very end.
#[test]
fn a_run_that_fails_late_leaves_no_video() {
    let Some(t) = setup("video-late") else {
        return;
    };
    let input = t.clip("in.mp4", 20);
    // Results and half written ones, next to the source.
    let videos = || {
        std::fs::read_dir(t.folder.path())
            .unwrap()
            .filter(|e| e.as_ref().unwrap().path().extension() == Some("mkv".as_ref()))
            .count()
    };
    let payload = t.payload(&input);
    for stop in [false, true] {
        let job = t.app.jobs.start(JobKind::Queue);
        let sessions = t.app.paths.data.join("video-sessions");
        let mut reached = false;
        let outcome = upscale_video(
            &t.app,
            &job,
            &payload,
            &mut |info| {
                if info.message != "Finalizing video..." {
                    return;
                }
                reached = true;
                if stop {
                    t.app.jobs.stop(JobKind::Queue);
                    return;
                }
                // Like a disk that lost what was written.
                let id = info.session_id.as_ref().unwrap();
                let segments = sessions.join(id).join("segments");
                for entry in std::fs::read_dir(segments).unwrap() {
                    std::fs::write(entry.unwrap().path(), "lost").unwrap();
                }
            },
            &mut |_| {},
        );
        t.app.jobs.finish(&job);
        assert!(reached);
        if stop {
            assert!(outcome.unwrap().is_none());
        } else {
            assert!(outcome.is_err());
        }
        assert_eq!(videos(), 0, "stop: {stop}");
    }

    let silent = testing::script(t.folder.path(), "silent", "exit /b 0", "exit 0");
    let models = t.folder.path().join("models");
    std::fs::create_dir_all(&models).unwrap();
    std::fs::write(
        models.join("strange-x2.param"),
        "7767517\n2 2\nInput data 0 1 data\nMystery m 1 1 data out\n",
    )
    .unwrap();
    std::fs::write(models.join("strange-x2.bin"), "").unwrap();
    let path = serde_json::to_string(models.to_str().unwrap()).unwrap();
    t.app
        .store
        .set_ui(Some("customModelsPath"), Some(&path))
        .unwrap();
    t.app.upscalers.set_tools(Tools {
        upscayl_bin: Some(silent),
        ..Default::default()
    });
    let mut payload = payload;
    payload.model = "strange-x2".into();
    let job = t.app.jobs.start(JobKind::Queue);
    let error = upscale_video(&t.app, &job, &payload, &mut |_| {}, &mut |_| {});
    let error = error.unwrap_err().to_string();
    assert!(error.contains("was not produced"), "{error}");
    assert_eq!(videos(), 0);
}

#[test]
fn commands_report_to_the_page() {
    let Some(t) = setup("video-commands") else {
        return;
    };
    let input = t.clip("in.mp4", 20);
    let info = t
        .app
        .invoke(channels::GET_VIDEO_INFO, json!(input))
        .unwrap();
    assert_eq!(
        (&info["width"], &info["estimatedFrames"]),
        (&json!(96), &json!(20))
    );
    let payload = serde_json::to_value(t.payload(&input)).unwrap();
    t.app.send(channels::UPSCAYL_VIDEO, payload);
    let done = t.host.wait_for(channels::UPSCAYL_VIDEO_DONE);
    let segment = t.host.wait_for(channels::VIDEO_SEGMENT);
    assert_eq!(
        (&segment["index"], &segment["playable"]),
        (&json!(1), &json!(false))
    );
    let allowed = PathBuf::from(segment["path"].as_str().unwrap());
    assert!(t.host.calls().contains(&Call::AllowFile(allowed)));
    assert!(Path::new(done["outputPath"].as_str().unwrap()).is_file());
    let progress = t.host.events(channels::UPSCAYL_VIDEO_PROGRESS_INFO);
    assert_eq!(progress.last().unwrap()["percent"], json!(100.0));
    assert!(t.host.events(channels::UPSCAYL_ERROR).is_empty());

    t.host.clear();
    let mut batch = serde_json::to_value(t.payload(&input)).unwrap();
    batch["videoPaths"] = json!([input, t.path("missing.mp4"), input]);
    t.app.send(channels::BATCH_VIDEO_UPSCAYL, batch);
    let results = t.host.wait_for(channels::BATCH_VIDEO_DONE)["results"].clone();
    let status: Vec<&str> = results
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|r| r["status"].as_str())
        .collect();
    assert_eq!(status, ["done", "error"]);

    t.host.clear();
    t.app.send(channels::RESUME_VIDEO_SESSION, json!(".."));
    let error = t.host.wait_for(channels::UPSCAYL_ERROR);
    assert_eq!(error, json!("Video session not found: .."));

    // A session of version 2 is offered to be started again.
    let id = "vid_1700000000000_abc123";
    let folder = t.session_folder(id);
    std::fs::create_dir_all(&folder).unwrap();
    let old = json!({
        "sessionId": id, "inputVideo": input, "outputBasePath": t.folder.path(),
        "outputFile": t.path("old.mkv"), "model": "orca-sr-core-x2", "scale": "2",
        "useCustomWidth": false, "customWidth": "", "gpuId": "", "videoCodec": "vp9",
        "videoContainer": "mkv", "useHardwareEncoding": false, "fps": 25, "fpsRational": "25/1",
        "duration": 0.8, "totalFrames": 20, "chunkSize": 150, "totalChunks": 1,
        "completedChunks": [1]
    });
    std::fs::write(folder.join("manifest.json"), old.to_string()).unwrap();
    let list = t
        .app
        .invoke(channels::LIST_VIDEO_SESSIONS, Value::Null)
        .unwrap();
    assert_eq!(
        (&list[0]["sessionId"], &list[0]["legacy"]),
        (&json!(id), &json!(true))
    );
    t.host.clear();
    t.app.send(channels::RESUME_VIDEO_SESSION, json!(id));
    let done = t.host.wait_for(channels::UPSCAYL_VIDEO_DONE);
    assert_eq!(done["totalFrames"], json!(20));
    let list = t
        .app
        .invoke(channels::LIST_VIDEO_SESSIONS, Value::Null)
        .unwrap();
    assert_eq!(list, json!([]));
}

#[test]
fn audio_is_copied_and_subtitles_and_tags_stay() {
    let Some(t) = setup("video-streams") else {
        return;
    };
    let srt = t.path("lines.srt");
    std::fs::write(&srt, "1\n00:00:00,200 --> 00:00:00,900\nhello\n").unwrap();
    let input = t.path("in.mkv");
    output_of(
        &t.ffmpeg,
        &[
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=96x64:r=25:d=1",
            "-f",
            "lavfi",
            "-i",
            "sine=d=1",
            "-i",
            &srt,
            "-map",
            "0",
            "-map",
            "1",
            "-map",
            "2",
            "-c:v",
            "mpeg4",
            "-c:a",
            "aac",
            "-c:s",
            "srt",
            "-metadata:s:a:0",
            "language=jpn",
            &input,
        ],
    );
    let sound = |file: &str| {
        output_of(
            &t.ffmpeg,
            &[
                "-v", "error", "-i", file, "-map", "0:a:0", "-c", "copy", "-f", "md5", "-",
            ],
        )
    };
    for resumable in [true, false] {
        let mut payload = t.payload(&input);
        payload.video_codec = "h264".into();
        payload.video_container = "mp4".into();
        payload.video_quality = "compact".into();
        payload.resumable = resumable;
        let (done, _, warnings) = t.run(&payload, None);
        let output = done.unwrap().output_path;
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(sound(&output), sound(&input));
        let found = t.probe(&output, "stream=codec_name:stream_tags=language");
        assert!(
            found.contains("aac,jpn") && found.contains("mov_text"),
            "{found}"
        );
    }
}

/// A script in place of RIFE that gives every picture twice.
#[test]
fn rife_gets_the_frames_of_each_segment() {
    let turn = ENVIRONMENT.write().unwrap_or_else(PoisonError::into_inner);
    let Some(t) = setup_with("video-rife", Turn::Alone(turn)) else {
        return;
    };
    let rife = testing::script(
        t.folder.path(),
        "rife",
        "for %%f in (\"%~2\\*.png\") do (copy \"%%f\" \"%~4\\%%~nf_a.png\" >nul & \
         copy \"%%f\" \"%~4\\%%~nf_b.png\" >nul)",
        "for f in \"$2\"/*.png; do n=$(basename \"$f\" .png); cp \"$f\" \"$4/${n}_a.png\"; \
         cp \"$f\" \"$4/${n}_b.png\"; done",
    );
    let input = t.clip("in.mp4", 160);
    let mut payload = t.payload(&input);
    payload.frame_interpolation = 2;
    payload.resumable = false;
    std::env::set_var("UPSCAYL_RIFE_PATH", &rife);
    let (done, _, _) = t.run(&payload, None);
    std::env::remove_var("UPSCAYL_RIFE_PATH");
    let done = done.unwrap();
    assert_eq!(done.interpolation_engine_used.as_deref(), Some("rife"));
    assert_eq!(t.frames(&done.output_path).len(), 320);
    assert_eq!(
        t.probe(&done.output_path, "stream=r_frame_rate")
            .lines()
            .next(),
        Some("50/1")
    );
}

/// Scenes and the frames that change them, for the automatic mixture and the
/// differential processing.
mod scenes {
    pub type Size = (usize, usize);

    /// For most tests.
    pub const SMALL: Size = (160, 96);
    /// For the differential processing: in a smaller frame, computing parts
    /// costs as much as computing all of it.
    pub const LARGE: Size = (320, 192);

    /// Flat areas with hard outlines.
    pub fn drawn((width, height): Size, n: usize) -> Vec<u8> {
        picture((width, height), |x, y| {
            let (cx, cy) = ((x + n * 2) / 48, y / 48);
            let edge = (x + n * 2) % 48 < 2 || y % 48 < 2;
            match (edge, (cx + cy) % 2) {
                (true, _) => [40, 40, 40],
                (false, 0) => [150, 100, 110],
                (false, _) => [90, 120, 160],
            }
        })
    }

    /// Like `drawn`, but with more colours, so that it is not taken for text.
    pub fn cartoon((width, height): Size, n: usize) -> Vec<u8> {
        const COLOURS: [[u8; 3]; 6] = [
            [150, 100, 110],
            [90, 120, 160],
            [120, 150, 90],
            [170, 140, 80],
            [110, 90, 140],
            [80, 140, 140],
        ];
        picture((width, height), |x, y| {
            let edge = (x + n * 2) % 48 < 2 || y % 48 < 2;
            let cell = (x + n * 2) / 48 + 3 * (y / 48);
            if edge {
                [40, 40, 40]
            } else {
                COLOURS[cell % COLOURS.len()]
            }
        })
    }

    /// Soft light with grain.
    pub fn filmed((width, height): Size, n: usize) -> Vec<u8> {
        picture((width, height), |x, y| {
            let grain = (x.wrapping_mul(7919) ^ (y + n).wrapping_mul(104_729)) % 23;
            let base = 70 + (x + 2 * n) * 60 / width + y * 30 / height + grain;
            [base as u8, (base + 10) as u8, (base - 10) as u8]
        })
    }

    /// A still background and a small square that runs along the border.
    pub fn little_motion((width, height): Size, n: usize) -> Vec<u8> {
        let around = 2 * (width - 24 + height - 24);
        let at = n * 11 % around;
        let (right, down) = (width - 24, height - 24);
        let (left, top) = match at {
            a if a < right => (a, 0),
            a if a < right + down => (right, a - right),
            a if a < 2 * right + down => (2 * right + down - a, down),
            a => (0, around - a),
        };
        let mut frame = filmed((width, height), 0);
        for y in top..top + 24 {
            for x in left..left + 24 {
                frame[(y * width + x) * 4..][..3].copy_from_slice(&[200, 30, (n % 200) as u8]);
            }
        }
        frame
    }

    /// A still drawing and a small square that runs along the border.
    pub fn drawn_motion(size: Size, n: usize) -> Vec<u8> {
        let mut frame = cartoon(size, 0);
        let (moved, still) = (little_motion(size, n), filmed(size, 0));
        for (out, (moved, still)) in frame
            .chunks_exact_mut(4)
            .zip(moved.chunks_exact(4).zip(still.chunks_exact(4)))
        {
            if moved != still {
                out.copy_from_slice(moved);
            }
        }
        frame
    }

    fn picture((width, height): Size, colour: impl Fn(usize, usize) -> [u8; 3]) -> Vec<u8> {
        let mut frame = Vec::with_capacity(width * height * 4);
        for y in 0..height {
            for x in 0..width {
                frame.extend(colour(x, y));
                frame.push(255);
            }
        }
        frame
    }
}

/// How much the tinted members add to a colour when they are all of the mixture.
const TINT: f32 = 0.2;

impl Setup {
    fn models(&self) -> PathBuf {
        self.resources.path().join("resources/models")
    }

    /// Put the bundled core model in place of the stand-in.
    fn real_model(&self) {
        for name in ["orca-sr-core-x2.param", "orca-sr-core-x2.bin"] {
            std::fs::copy(repository_models().join(name), self.models().join(name)).unwrap();
        }
    }

    /// Add the other members of the family, tinted: real footage turns red,
    /// anime green.
    fn members(&self) {
        model::tinted(&self.models(), "orca-sr-real-x2", 0, TINT);
        model::tinted(&self.models(), "orca-sr-anime-x2", 1, TINT);
    }

    /// A lossless video of these frames.
    fn raw_clip(&self, name: &str, (width, height): scenes::Size, frames: &[Vec<u8>]) -> String {
        let raw = self.path("frames.rgba");
        std::fs::write(&raw, frames.concat()).unwrap();
        let path = self.path(name);
        let size = format!("{width}x{height}");
        output_of(
            &self.ffmpeg,
            &[
                "-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgba", "-s", &size, "-r", "25",
                "-i", &raw, "-c:v", "ffv1", "-pix_fmt", "bgr0", &path,
            ],
        );
        path
    }

    /// The mean red, green and blue of every frame.
    fn colours(&self, file: &str) -> Vec<[f64; 3]> {
        let pixels = output_of(
            &self.ffmpeg,
            &[
                "-v",
                "error",
                "-i",
                file,
                "-vf",
                "scale=in_color_matrix=bt709:in_range=tv:flags=area+accurate_rnd+full_chroma_int,\
                 scale=16:16:flags=area,format=rgb24",
                "-fps_mode",
                "passthrough",
                "-f",
                "rawvideo",
                "pipe:1",
            ],
        );
        pixels
            .chunks_exact(16 * 16 * 3)
            .map(|frame| {
                let mean = |c| {
                    let sum: u32 = frame.iter().skip(c).step_by(3).map(|&v| u32::from(v)).sum();
                    f64::from(sum) / 256.0
                };
                [mean(0), mean(1), mean(2)]
            })
            .collect()
    }
}

/// Two scenes of 170 and 60 frames, with a flash in the first.
fn two_scenes() -> Vec<Vec<u8>> {
    let size = scenes::SMALL;
    let mut frames: Vec<_> = (0..170).map(|n| scenes::drawn(size, n)).collect();
    frames.extend((0..60).map(|n| scenes::filmed(size, n)));
    for frame in &mut frames[60..62] {
        frame.chunks_exact_mut(4).for_each(|p| p[..3].fill(250));
    }
    frames
}

#[test]
fn every_scene_gets_its_mixture_also_after_a_resume() {
    let Some(t) = setup("video-auto") else {
        return;
    };
    t.members();
    let frames = two_scenes();
    let input = t.raw_clip("scenes.mkv", scenes::SMALL, &frames);
    let members = upn_core::family::available(&t.app.paths);
    assert!(members.real.is_some() && members.anime.is_some());
    let mix_of = |frame: &[u8]| {
        let (w, h) = (scenes::SMALL.0 as u32, scenes::SMALL.1 as u32);
        let shares = upn_core::content::look(frame, w, h);
        upn_core::family::Mix::from_shares(&shares, &members)
    };
    let (drawn, filmed) = (mix_of(&frames[0]), mix_of(&frames[170]));
    assert_ne!(drawn, filmed, "the test needs two mixtures");

    let mut payload = t.payload(&input);
    let (core, _, _) = t.run(&payload, None);
    let core = t.colours(&core.unwrap().output_path);
    payload.model = "orca-sr-auto-x2".into();
    let (done, _, warnings) = t.run(&payload, None);
    let done = done.unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let auto = t.colours(&done.output_path);
    assert_eq!(auto.len(), 230);
    for (n, (auto, core)) in auto.iter().zip(&core).enumerate() {
        if (58..64).contains(&n) {
            continue;
        }
        let mix = if n < 170 { drawn } else { filmed };
        for (channel, quarters) in [(0, mix.real), (1, mix.anime), (2, 0)] {
            let expected = f64::from(TINT) * 255.0 * f64::from(quarters) / 4.0;
            let found = auto[channel] - core[channel];
            assert!(
                (found - expected).abs() < 5.0,
                "frame {n}: {found} {expected} {mix:?}"
            );
        }
    }
    let used = done.models_used.unwrap();
    let share = |a: u8, b: u8| (170.0 * f64::from(a) + 60.0 * f64::from(b)) / 920.0;
    assert!(
        (used.real - share(drawn.real, filmed.real)).abs() < 1e-9,
        "{used:?}"
    );
    assert!(
        (used.anime - share(drawn.anime, filmed.anime)).abs() < 1e-9,
        "{used:?}"
    );

    // The second segment holds the cut.
    let expected = t.frames(&done.output_path);
    let (stopped, id, _) = t.run(&payload, Some(200));
    assert!(stopped.is_none());
    let (resumed, _, warnings) = t.run(&t.resume(&payload, &id), None);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(t.frames(&resumed.unwrap().output_path), expected);
}

#[test]
fn auto_without_members_is_the_core_model() {
    let Some(t) = setup("video-auto-core") else {
        return;
    };
    let frames: Vec<_> = (0..20).map(|n| scenes::drawn(scenes::SMALL, n)).collect();
    let input = t.raw_clip("in.mkv", scenes::SMALL, &frames);
    let mut payload = t.payload(&input);
    let (core, _, _) = t.run(&payload, None);
    let expected = t.frames(&core.unwrap().output_path);
    payload.model = "orca-sr-auto-x2".into();
    let (done, _, warnings) = t.run(&payload, None);
    let done = done.unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(done.model, "orca-sr-auto-x2");
    assert!(done
        .output_path
        .ends_with("in_upscayl_orca-sr-auto-x2_2x.mkv"));
    assert_eq!(t.frames(&done.output_path), expected);
    assert_eq!(done.models_used.unwrap().core, 1.0);
}

#[test]
fn a_gif_with_auto_says_that_the_core_model_was_used() {
    let Some(t) = setup("video-auto-gif") else {
        return;
    };
    // Also with members: a GIF is not mixed.
    t.members();
    let frames: Vec<_> = (0..3).map(|n| scenes::drawn(scenes::SMALL, n)).collect();
    let clip = t.raw_clip("in.mkv", scenes::SMALL, &frames);
    let input = t.path("in.gif");
    output_of(&t.ffmpeg, &["-v", "error", "-i", &clip, &input]);
    let mut payload = t.payload(&input);
    payload.model = "orca-sr-auto-x2".into();
    payload.keep_gif = true;
    let expected = upn_core::video::expected_output(&t.app, &payload)
        .unwrap()
        .unwrap();
    let (done, _, _) = t.run(&payload, None);
    let done = done.unwrap();
    assert_eq!(done.model, "orca-sr-core-x2");
    assert_eq!(std::path::Path::new(&done.output_path), expected);
    assert!(done
        .output_path
        .ends_with("in_upscayl_orca-sr-core-x2_2x.gif"));
    assert_eq!(done.models_used.unwrap().core, 1.0);
}

#[test]
fn exact_differential_processing_changes_no_byte() {
    let Some(t) = setup("video-differential") else {
        return;
    };
    // The exactness is claimed for the model that users run.
    t.real_model();
    // Motion along all borders and corners, then a cut to full motion, over a
    // segment border.
    let size = scenes::LARGE;
    let mut frames: Vec<_> = (0..152).map(|n| scenes::little_motion(size, n)).collect();
    frames.extend((0..10).map(|n| scenes::filmed(size, n)));
    let input = t.raw_clip("in.mkv", size, &frames);
    let mut payload = t.payload(&input);
    payload.differential = "off".into();
    let (full, _, _) = t.run(&payload, None);
    let full = full.unwrap();
    assert_eq!(full.reused_share, None);
    let expected = t.frames(&full.output_path);
    assert_eq!(expected.len(), 162);

    payload.differential = "exact".into();
    let (done, _, _) = t.run(&payload, None);
    let done = done.unwrap();
    assert!(done.reused_share.unwrap() > 0.6, "{:?}", done.reused_share);
    assert_eq!(t.frames(&done.output_path), expected);

    payload.differential = "noise".into();
    let (done, _, _) = t.run(&payload, None);
    let done = done.unwrap();
    assert!(done.reused_share.unwrap() > 0.5, "{:?}", done.reused_share);
    assert_eq!(t.frames(&done.output_path).len(), 162);
}

/// `two_scenes` with a drawing that is judged as one.
fn cartoon_scenes() -> Vec<Vec<u8>> {
    let mut frames = two_scenes();
    for (n, frame) in frames.iter_mut().enumerate().take(170) {
        if !(60..62).contains(&n) {
            *frame = scenes::cartoon(scenes::SMALL, n);
        }
    }
    frames
}

/// How much of a frame is drawn, as the judge sees it.
fn anime_share(frame: &[u8], (width, height): scenes::Size) -> f32 {
    upn_core::content::look(frame, width as u32, height as u32).anime
}

impl Setup {
    /// A stand-in for the anime model of videos that turns everything green.
    fn anime_model(&self) {
        model::tinted(&self.models(), ANIME_VIDEO_ID, 1, TINT);
    }

    fn auto(&self, input: &str, effort: Effort) -> VideoUpscaylPayload {
        VideoUpscaylPayload {
            model: "orca-sr-auto-x2".into(),
            effort,
            ..self.payload(input)
        }
    }
}

/// `found` is three quarters of `core` and one of `anime` in every channel.
fn assert_mixed(found: &[[f64; 3]], core: &[[f64; 3]], anime: &[[f64; 3]]) {
    for (n, (found, (core, anime))) in found.iter().zip(core.iter().zip(anime)).enumerate() {
        // But for the flash, which is too bright to get greener.
        let two = anime[1] - core[1] > 30.0 || core[1] > 200.0;
        assert!(two, "the test needs two models");
        for c in 0..3 {
            let expected = 0.75 * core[c] + 0.25 * anime[c];
            assert!(
                (found[c] - expected).abs() < 1.5,
                "frame {n}: {found:?} {core:?} {anime:?}"
            );
        }
    }
}

#[test]
fn only_drawn_scenes_get_the_anime_model_also_after_a_resume() {
    let Some(t) = setup("video-effort") else {
        return;
    };
    t.anime_model();
    let frames = cartoon_scenes();
    assert!(anime_share(&frames[0], scenes::SMALL) >= DRAWN_SCENE);
    assert!(anime_share(&frames[170], scenes::SMALL) < DRAWN_SCENE);
    let input = t.raw_clip("scenes.mkv", scenes::SMALL, &frames);
    let mut payload = t.payload(&input);
    let core = t.run(&payload, None).0.unwrap().output_path;
    payload.model = ANIME_VIDEO_ID.into();
    let anime = t.run(&payload, None).0.unwrap().output_path;

    let payload = t.auto(&input, Effort::High);
    let (done, _, warnings) = t.run(&payload, None);
    let done = done.unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(
        done.output_path
            .ends_with("scenes_upscayl_orca-sr-auto-x2-high_2x.mkv"),
        "{}",
        done.output_path
    );
    let found = t.colours(&done.output_path);
    assert_eq!(found.len(), 230);
    assert_mixed(&found[..170], &t.colours(&core), &t.colours(&anime));
    // The other scene is the core model alone, restored (see the mixer), which
    // moves the colours only a little.
    let expected = t.frames(&done.output_path);
    for (found, plain) in found[170..].iter().zip(&t.colours(&core)[170..]) {
        for c in 0..3 {
            assert!((found[c] - plain[c]).abs() < 3.0, "{found:?} {plain:?}");
        }
    }
    let used = done.models_used.unwrap();
    assert!((used.anime - 0.25 * 170.0 / 230.0).abs() < 1e-9, "{used:?}");
    assert_eq!(used.real, 0.0);
    assert!((used.core + used.anime - 1.0).abs() < 1e-9, "{used:?}");

    // Resumed with the saved effort, whatever the request says now.
    let (stopped, id, _) = t.run(&payload, Some(200));
    assert!(stopped.is_none());
    assert_eq!(t.manifest(&id)["effort"], "high");
    let again = VideoUpscaylPayload {
        effort: Effort::Medium,
        ..t.resume(&payload, &id)
    };
    let (resumed, _, warnings) = t.run(&again, None);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(t.frames(&resumed.unwrap().output_path), expected);

    // Finished parts of another effort are not mixed in.
    let (_, id, _) = t.run(&payload, Some(200));
    let mut manifest = t.manifest(&id);
    manifest.as_object_mut().unwrap().remove("effort");
    let file = t.session_folder(&id).join("manifest.json");
    std::fs::write(file, manifest.to_string()).unwrap();
    let (resumed, _, warnings) = t.run(&t.resume(&payload, &id), None);
    assert!(warnings[0].contains("changed"), "{warnings:?}");
    assert_eq!(
        t.frames(&resumed.unwrap().output_path),
        t.frames(&core),
        "without an effort it is medium"
    );
}

#[test]
fn sessions_of_low_and_medium_are_as_before_and_names_differ_by_level() {
    let Some(t) = setup("video-levels") else {
        return;
    };
    t.anime_model();
    let input = t.clip("in.mp4", 320);
    let name = |effort| {
        let expected = upn_core::video::expected_output(&t.app, &t.auto(&input, effort));
        let path = expected.unwrap().unwrap();
        path.file_name().unwrap().to_str().unwrap().to_string()
    };
    assert_eq!(name(Effort::Medium), "in_upscayl_orca-sr-auto-x2_2x.mkv");
    assert_eq!(name(Effort::Low), name(Effort::Medium));
    assert_eq!(name(Effort::High), "in_upscayl_orca-sr-auto-x2-high_2x.mkv");
    assert_eq!(
        name(Effort::XHigh),
        "in_upscayl_orca-sr-auto-x2-xhigh_2x.mkv"
    );

    let saved = |effort| {
        let (_, id, _) = t.run(&t.auto(&input, effort), Some(200));
        let manifest = t.manifest(&id);
        (manifest["effort"].clone(), manifest["modelHash"].clone())
    };
    let (medium, low) = (saved(Effort::Medium), saved(Effort::Low));
    let (high, xhigh) = (saved(Effort::High), saved(Effort::XHigh));
    assert_eq!(medium.0, Value::Null);
    assert_eq!(low.0, "low");
    assert_eq!(low.1, medium.1);
    assert_ne!(high.1, medium.1);
    assert_ne!(xhigh.1, high.1);
}

#[test]
fn without_the_anime_model_the_job_warns_and_goes_on() {
    let Some(t) = setup("video-no-anime") else {
        return;
    };
    let frames: Vec<_> = (0..20).map(|n| scenes::cartoon(scenes::SMALL, n)).collect();
    let input = t.raw_clip("in.mkv", scenes::SMALL, &frames);
    let medium = t.run(&t.auto(&input, Effort::Medium), None).0.unwrap();
    let (done, _, warnings) = t.run(&t.auto(&input, Effort::High), None);
    let done = done.unwrap();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains(ANIME_VIDEO_ID), "{warnings:?}");
    assert_eq!(t.frames(&done.output_path), t.frames(&medium.output_path));
    let used = done.models_used.unwrap();
    assert_eq!((used.anime, used.core), (0.0, 1.0));
}

/// The path through picture files, which interpolation with RIFE takes.
#[test]
fn drawn_scenes_are_mixed_through_picture_files_too() {
    let turn = ENVIRONMENT.write().unwrap_or_else(PoisonError::into_inner);
    let Some(t) = setup_with("video-effort-rife", Turn::Alone(turn)) else {
        return;
    };
    t.anime_model();
    let rife = testing::script(
        t.folder.path(),
        "rife",
        "for %%f in (\"%~2\\*.png\") do (copy \"%%f\" \"%~4\\%%~nf_a.png\" >nul & \
         copy \"%%f\" \"%~4\\%%~nf_b.png\" >nul)",
        "for f in \"$2\"/*.png; do n=$(basename \"$f\" .png); cp \"$f\" \"$4/${n}_a.png\"; \
         cp \"$f\" \"$4/${n}_b.png\"; done",
    );
    let frames: Vec<_> = (0..10).map(|n| scenes::cartoon(scenes::SMALL, n)).collect();
    let input = t.raw_clip("in.mkv", scenes::SMALL, &frames);
    std::env::set_var("UPSCAYL_RIFE_PATH", &rife);
    let run = |model: &str, effort| {
        let mut payload = t.auto(&input, effort);
        payload.model = model.into();
        payload.frame_interpolation = 2;
        payload.resumable = false;
        let done = t.run(&payload, None).0.unwrap();
        assert_eq!(done.interpolation_engine_used.as_deref(), Some("rife"));
        t.colours(&done.output_path)
    };
    let core = run("orca-sr-core-x2", Effort::Medium);
    let anime = run(ANIME_VIDEO_ID, Effort::Medium);
    let found = run("orca-sr-auto-x2", Effort::High);
    std::env::remove_var("UPSCAYL_RIFE_PATH");
    assert_eq!(found.len(), 20);
    assert_mixed(&found, &core, &anime);
}

#[test]
fn exact_differential_processing_changes_no_byte_of_a_mixture() {
    let Some(t) = setup("video-effort-differential") else {
        return;
    };
    t.real_model();
    for end in ["param", "bin"] {
        let name = format!("{ANIME_VIDEO_ID}.{end}");
        std::fs::copy(repository_models().join(&name), t.models().join(name)).unwrap();
    }
    // Not a multiple of the blocks of 16, so mirrored parts lie off their grid.
    let size = (328, 192);
    // Drawn, not drawn, and drawn again: the anime model sits out in between.
    let mut frames: Vec<_> = (0..12).map(|n| scenes::drawn_motion(size, n)).collect();
    frames.extend((0..8).map(|n| scenes::little_motion(size, n)));
    frames.extend((12..24).map(|n| scenes::drawn_motion(size, n)));
    assert!(anime_share(&frames[0], size) >= DRAWN_SCENE);
    assert!(anime_share(&frames[12], size) < DRAWN_SCENE);
    let input = t.raw_clip("in.mkv", size, &frames);
    for effort in [Effort::High, Effort::XHigh] {
        let mut payload = t.auto(&input, effort);
        payload.resumable = false;
        payload.differential = "off".into();
        let (full, _, warnings) = t.run(&payload, None);
        let full = full.unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(full.models_used.unwrap().anime > 0.1);
        let expected = t.frames(&full.output_path);
        assert_eq!(expected.len(), 32);
        payload.differential = "exact".into();
        let done = t.run(&payload, None).0.unwrap();
        assert!(done.reused_share.unwrap() > 0.6, "{:?}", done.reused_share);
        assert_eq!(t.frames(&done.output_path), expected, "{effort:?}");
    }

    // A film alone, which is restored in every frame.
    let film: Vec<_> = (0..24).map(|n| scenes::little_motion(size, n)).collect();
    let input = t.raw_clip("film.mkv", size, &film);
    let mut payload = t.auto(&input, Effort::High);
    payload.resumable = false;
    payload.differential = "off".into();
    let full = t.run(&payload, None).0.unwrap();
    assert_eq!(full.models_used.unwrap().anime, 0.0);
    let expected = t.frames(&full.output_path);
    payload.differential = "exact".into();
    let done = t.run(&payload, None).0.unwrap();
    assert!(done.reused_share.unwrap() > 0.6, "{:?}", done.reused_share);
    assert_eq!(t.frames(&done.output_path), expected);
}

/// Not a test: times one job. Set UPN_MEASURE_INPUT, and if wanted _MODEL,
/// _DIFFERENTIAL, _HARDWARE and _RESOURCES (adds tinted family members). Run
/// one at a time with `--ignored --nocapture`.
#[test]
#[ignore = "a measurement, needs a video"]
fn measure() {
    let var = |name: &str| std::env::var(format!("UPN_MEASURE_{name}")).ok();
    let (Some(t), Some(input)) = (setup("video-measure"), var("INPUT")) else {
        return;
    };
    t.real_model();
    if var("RESOURCES").is_some() {
        t.members();
    }
    let mut payload = t.payload(&input);
    payload.model = var("MODEL").unwrap_or_else(|| "orca-sr-core-x2".into());
    payload.differential = var("DIFFERENTIAL").unwrap_or_else(|| "exact".into());
    payload.video_codec = "h264".into();
    payload.video_container = "mp4".into();
    payload.video_quality = "balanced".into();
    payload.use_hardware_encoding = var("HARDWARE").is_some();
    let started = std::time::Instant::now();
    let (done, _, _) = t.run(&payload, None);
    let done = done.unwrap();
    println!(
        "{:.1} s, {} frames, {} skipped, reused {:?}, {:?}, {}",
        started.elapsed().as_secs_f64(),
        done.total_frames,
        done.skipped_duplicate_frames,
        done.reused_share,
        done.models_used,
        done.used_encoder
    );
    for call in t.host.calls() {
        if let Call::Log(line) = call {
            println!("{line}");
        }
    }
}

/// A picture that begins after the sound, as in many recordings: the frames
/// must not move to the front.
#[test]
fn a_late_picture_stays_in_step_with_the_sound() {
    let Some(t) = setup("video-late") else {
        return;
    };
    let input = t.path("late.mkv");
    // Sound without encoder delay: compressed sound can start a little before
    // zero, and FFmpeg versions differ in whether that moves the picture, which
    // would change the number of frames by one.
    output_of(
        &t.ffmpeg,
        &[
            "-v",
            "error",
            "-itsoffset",
            "1",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=96x64:r=25:d=1",
            "-f",
            "lavfi",
            "-i",
            "sine=d=2",
            "-c:v",
            "mpeg4",
            "-c:a",
            "pcm_s16le",
            &input,
        ],
    );
    assert_eq!(
        t.probe(&input, "stream=start_time"),
        "1.000000\n0.000000",
        "the clip itself"
    );
    let (done, _, warnings) = t.run(&t.payload(&input), None);
    assert!(warnings.is_empty(), "{warnings:?}");
    let frames = t.frames(&done.unwrap().output_path);
    // One second of the first picture, then the video.
    assert_eq!(frames.len(), 50, "{frames:?}");
    assert_eq!(frames[0], frames[24], "{frames:?}");
    assert_ne!(frames[25], frames[49], "{frames:?}");
}
