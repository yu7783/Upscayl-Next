//! The job queue. The model is a PyTorch file, so that the jobs run in a script
//! that stands in for Python and no GPU is needed.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use upn_core::fallback::Tools;
use upn_core::jobs::JobKind;
use upn_core::testing::{self, script, Call, RecordingHost, TempFolder};
use upn_core::{channels, App};

struct Setup {
    app: Arc<App>,
    host: Arc<RecordingHost>,
    folder: TempFolder,
}

/// The stand-in copies the input to the output; `slow` waits first.
fn setup(name: &str, slow: bool) -> Setup {
    let folder = TempFolder::new(name);
    let (app, host) = testing::app(folder.path());
    let native = folder.path().join("native");
    std::fs::create_dir_all(native.join("upscayl_native")).unwrap();
    std::fs::write(native.join("upscayl_native/__main__.py"), "").unwrap();
    let wait = if slow {
        "\"%SystemRoot%\\System32\\ping.exe\" -n 30 127.0.0.1 >nul\r\n"
    } else {
        ""
    };
    let python = script(
        folder.path(),
        "python",
        &format!("{wait}copy /y \"%~3\" \"%~5\" >nul"),
        &format!("{}cp \"$3\" \"$5\"", if slow { "sleep 30\n" } else { "" }),
    );
    app.upscalers.set_tools(Tools {
        upscayl_bin: None,
        python: Some(python),
        native_dir: native,
    });
    let models = folder.path().join("models");
    std::fs::create_dir_all(&models).unwrap();
    std::fs::write(models.join("fake-4x.pth"), "x").unwrap();
    let path = json!(models.to_str()).to_string();
    app.store
        .set_ui(Some("customModelsPath"), Some(&path))
        .unwrap();
    Setup { app, host, folder }
}

impl Setup {
    fn picture(&self, name: &str) -> PathBuf {
        let path = self.folder.path().join(name);
        image::RgbImage::from_pixel(8, 6, image::Rgb([10, 200, 30]))
            .save(&path)
            .unwrap();
        path
    }

    fn payload(&self, image: &Path, overwrite: bool) -> Value {
        let out = self.folder.path().join("out");
        std::fs::create_dir_all(&out).unwrap();
        json!({"imagePath": image.to_str(), "outputPath": out.to_str(), "model": "fake-4x.pth",
               "scale": "4", "saveImageAs": "png", "overwrite": overwrite})
    }

    fn call(&self, channel: &str, payload: Value) -> Value {
        self.app.invoke(channel, payload).unwrap()
    }

    fn add(&self, kind: &str, payload: Value) -> Value {
        self.call(
            channels::QUEUE_ADD,
            json!({"type": kind, "label": kind, "payload": payload}),
        )
    }

    /// Wait until nothing runs.
    fn finished(&self) -> Value {
        let limit = Instant::now() + Duration::from_secs(20);
        loop {
            let snapshot = self.call(channels::QUEUE_GET, Value::Null);
            if snapshot["isRunning"] == json!(false) {
                return snapshot;
            }
            assert!(Instant::now() < limit, "{snapshot}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn run(&self, kind: &str, payload: Value) -> Value {
        self.add(kind, payload);
        self.call(channels::QUEUE_START, Value::Null);
        let jobs = self.finished()["jobs"].clone();
        jobs.as_array().unwrap().last().unwrap().clone()
    }
}

#[test]
fn queued_pictures_respect_the_overwrite_setting() {
    let setup = setup("queue-run", false);
    let image = setup.picture("a.png");
    let job = setup.run("image", setup.payload(&image, false));
    assert_eq!(job["status"], "done", "{job}");
    assert_eq!(job["progress"], 100);
    let output = PathBuf::from(job["outputPath"].as_str().unwrap());
    assert!(job["id"].as_str().unwrap().starts_with("job-"));
    assert!(setup.host.calls().contains(&Call::Notify(
        "Upscayl-Next Queue".into(),
        "Finished 1 queued job(s)!".into()
    )));
    assert!(!setup.host.events(channels::QUEUE_UPDATE).is_empty());

    let first = std::fs::metadata(&output).unwrap().modified().unwrap();
    std::thread::sleep(Duration::from_millis(1100));
    let job = setup.run("image", setup.payload(&image, false));
    assert_eq!(job["status"], "done");
    assert_eq!(
        std::fs::metadata(&output).unwrap().modified().unwrap(),
        first
    );
    setup.run("image", setup.payload(&image, true));
    assert!(std::fs::metadata(&output).unwrap().modified().unwrap() > first);
    // A double upscale is never mistaken for a single one.
    let twice = setup.run("double", setup.payload(&image, false));
    assert_eq!(twice["status"], "done", "{twice}");
    assert_ne!(twice["outputPath"], job["outputPath"]);
}

#[test]
fn stop_leaves_the_queue_alone_and_cancel_stops_only_the_queue_job() {
    let setup = setup("queue-stop", true);
    let image = setup.picture("a.png");
    setup.add("image", setup.payload(&image, true));
    setup.add("image", setup.payload(&image, true));
    let other = setup.app.jobs.start(JobKind::Interactive);
    setup.call(channels::QUEUE_START, Value::Null);
    setup.app.send(channels::STOP, Value::Null);
    std::thread::sleep(Duration::from_millis(300));
    let snapshot = setup.call(channels::QUEUE_GET, Value::Null);
    assert_eq!(snapshot["jobs"][0]["status"], "running", "{snapshot}");
    let running = snapshot["jobs"][0]["id"].clone();
    // The running job cannot be removed.
    let kept = setup.call(channels::QUEUE_REMOVE, running);
    assert_eq!(kept["jobs"].as_array().unwrap().len(), 2);

    let next = setup.app.jobs.start(JobKind::Interactive);
    setup.call(channels::QUEUE_CANCEL, Value::Null);
    let snapshot = setup.finished();
    assert!(other.stopped() && !next.stopped());
    assert_eq!(snapshot["jobs"][0]["status"], "cancelled", "{snapshot}");
    assert_eq!(snapshot["jobs"][0]["error"], "Cancelled by user");
    assert_eq!(snapshot["jobs"][1]["status"], "pending");
    assert_eq!(snapshot["isPaused"], true);
    let out = setup.folder.path().join("out");
    assert_eq!(std::fs::read_dir(out).unwrap().count(), 0);
    assert!(!setup
        .host
        .calls()
        .iter()
        .any(|c| matches!(c, Call::Notify(..))));
}

#[test]
fn waiting_jobs_are_reordered_removed_and_cleared() {
    let setup = setup("queue-order", false);
    let missing = setup.folder.path().join("none.png");
    let failed = setup.run("image", setup.payload(&missing, false));
    assert_eq!(failed["status"], "error");
    assert!(!failed["error"].as_str().unwrap().is_empty());
    let ids = |snapshot: &Value| -> Vec<Value> {
        let jobs = snapshot["jobs"].as_array().unwrap();
        jobs.iter().map(|job| job["id"].clone()).collect()
    };
    let payload = setup.payload(&missing, false);
    setup.add("image", payload.clone());
    setup.add("video", payload.clone());
    let all = ids(&setup.add("batch", payload));
    let move_up = |id: &Value| {
        let request = json!({"jobId": id, "direction": "up"});
        ids(&setup.call(channels::QUEUE_REORDER, request))
    };
    let order = move_up(&all[2]);
    assert_eq!(
        order,
        [&all[0], &all[2], &all[1], &all[3]].map(Value::clone)
    );
    // Not before a job that already ran.
    assert_eq!(move_up(&all[2]), order);
    let removed = ids(&setup.call(channels::QUEUE_REMOVE, all[2].clone()));
    assert_eq!(removed, [&all[0], &all[1], &all[3]].map(Value::clone));
    let cleared = ids(&setup.call(channels::QUEUE_CLEAR, Value::Null));
    assert_eq!(cleared, [&all[1], &all[3]].map(Value::clone));
}

/// The process ends next: no further job may start.
#[test]
fn quit_ends_the_running_job_and_starts_no_other() {
    let setup = setup("queue-quit", true);
    let image = setup.picture("a.png");
    setup.add("image", setup.payload(&image, true));
    setup.add("image", setup.payload(&image, true));
    setup.call(channels::QUEUE_START, Value::Null);
    std::thread::sleep(Duration::from_millis(300));
    setup.app.quit();
    let snapshot = setup.finished();
    assert_eq!(snapshot["jobs"][0]["status"], "cancelled", "{snapshot}");
    assert_eq!(snapshot["jobs"][1]["status"], "pending", "{snapshot}");
}

/// The warnings of an animated GIF belong to its entry, not only to the page.
#[test]
fn a_queued_gif_keeps_its_warnings() {
    let Some(ffmpeg) = upn_core::process::find_executable("ffmpeg") else {
        eprintln!("skipped: no FFmpeg");
        return;
    };
    let setup = setup("queue-gif", false);
    // Out of GPU memory once, then the frames are copied.
    let python = script(
        setup.folder.path(),
        "memory",
        "if exist \"%~dp0once\" goto ok\r\necho x>\"%~dp0once\"\r\n\
         echo vkAllocateMemory failed -2 1>&2\r\nexit /b 1\r\n:ok\r\n\
         copy /y \"%~3\\*\" \"%~5\" >nul",
        "once=\"$(dirname \"$0\")/once\"\nif [ ! -e \"$once\" ]; then : > \"$once\"\n\
         echo 'vkAllocateMemory failed -2' >&2; exit 1; fi\ncp \"$3\"/* \"$5\"/",
    );
    let mut tools = setup.app.upscalers.tools();
    tools.python = Some(python);
    setup.app.upscalers.set_tools(tools);
    let gif = setup.folder.path().join("in.gif");
    let mut make = upn_core::process::command(&ffmpeg);
    make.args([
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "testsrc=size=16x16:rate=5",
    ])
    .args(["-frames:v", "2"])
    .arg(&gif);
    let made = upn_core::process::run(make, Duration::from_secs(30), None).unwrap();
    assert!(made.status.success(), "{}", made.stderr_text());
    let payload = json!({"videoPath": gif.to_str(), "outputPath": setup.folder.path().to_str(),
                         "model": "fake-4x.pth", "scale": "4"});
    let job = setup.run("video", payload);
    assert_eq!(job["status"], "done", "{job}");
    let warnings = job["warnings"].to_string();
    assert!(warnings.contains("smaller tile size"), "{job}");
}
