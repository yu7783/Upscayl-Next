//! The updater and the clean up after an update from version 2. GitHub is
//! answered by the test.

mod tools_common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[cfg(windows)]
use serde_json::json;
use tools_common::{sha256, Fake};
use upn_core::testing::{self, Call, RecordingHost, TempFolder};
use upn_core::tools::{self, InstallKind, Updater};
use upn_core::App;

const RELEASES: &str = "https://github.com/yu7783/Upscayl-Next/releases";

fn write(folder: &Path, name: &str, text: &str) {
    let file = folder.join(name);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

fn read(folder: &Path, name: &str) -> Option<String> {
    std::fs::read_to_string(folder.join(name)).ok()
}

#[test]
fn versions_checksums_lists_and_kinds() {
    assert!(tools::newer("3.0.0", "3.0.1"));
    assert!(tools::newer("3.0.0-alpha.0", "3.0.0"));
    assert!(tools::newer("3.0.0-beta.2", "3.0.0-beta.10"));
    assert!(tools::newer("3.9.0", "3.10.0"));
    assert!(!tools::newer("3.0.0", "3.0.0"));
    assert!(!tools::newer("3.0.0", "3.0.0-beta.1"));
    assert!(!tools::newer("3.0.0", "rubbish"));

    let hash = "A".repeat(64);
    let other = "b".repeat(64);
    let sums = format!("{other}  other-x.zip\r\n{hash} *x.zip\r\n");
    assert_eq!(
        tools::find_checksum(&sums, "x.zip"),
        Some(hash.to_lowercase())
    );
    assert_eq!(tools::find_checksum(&sums, "missing.zip"), None);

    let merged = tools::merge_file_lists(
        "\u{feff}old.dll\r\napp.exe\r\n",
        &["app.exe".into(), "resources\\x.bin".into()],
    );
    assert_eq!(merged, ["app.exe", "old.dll", "resources\\x.bin"]);

    let folder = TempFolder::new("tools-kind");
    let kind = |registered| tools::install_kind(folder.path(), registered);
    assert_eq!(kind(true), InstallKind::Portable);
    write(folder.path(), "install.json", "{}");
    assert_eq!(kind(false), InstallKind::Portable);
    write(folder.path(), "uninstall-files.txt", "");
    assert_eq!(kind(false), InstallKind::Folder);
    write(folder.path(), "uninstall.exe", "");
    write(folder.path(), "resources/upn-manifest.txt", "");
    assert_eq!(kind(false), InstallKind::Folder);
    assert_eq!(kind(true), InstallKind::Setup);
    std::fs::remove_file(folder.path().join("install.json")).unwrap();
    assert_eq!(kind(false), InstallKind::Setup);
}

struct Setup {
    app: Arc<App>,
    host: Arc<RecordingHost>,
    fake: Arc<Fake>,
    install: PathBuf,
    started: Arc<Mutex<Vec<PathBuf>>>,
    folder: TempFolder,
}

fn setup(name: &str) -> Setup {
    let folder = TempFolder::new(name);
    let install = folder.path().join("it's my app 日本語");
    std::fs::create_dir_all(&install).unwrap();
    let mut paths = testing::paths(folder.path());
    paths.exe = install.join("app.exe");
    let host = Arc::new(RecordingHost::default());
    Setup {
        app: App::new(host.clone(), paths),
        host,
        fake: Fake::new(),
        install,
        started: Arc::default(),
        folder,
    }
}

impl Setup {
    /// Publish a release with this file.
    fn release(&self, version: &str, name: &str, content: &[u8]) {
        self.fake.redirect(
            &format!("{RELEASES}/latest/download/latest.yml"),
            "https://files/latest.yml",
        );
        self.fake.file(
            "https://files/latest.yml",
            format!("version: {version}\r\nfiles:\r\n  - url: x\r\n"),
        );
        let base = format!("{RELEASES}/download/v{version}");
        self.fake.file(
            &format!("{base}/SHA256SUMS.txt"),
            format!("{}  {name}\n", sha256(content)),
        );
        self.fake.file(&format!("{base}/{name}"), content);
    }

    fn updater(&self) -> Updater {
        let started = self.started.clone();
        let scripts = self.started.clone();
        let work = self.install.join(".update");
        Updater {
            install: self.install.clone(),
            current: "3.0.0".into(),
            web: self.fake.web(),
            registered: false,
            setup: Box::new(move |file| {
                started.lock().unwrap().push(file.to_path_buf());
                Ok(())
            }),
            script: Box::new(move |file| {
                scripts.lock().unwrap().push(file.to_path_buf());
                std::fs::write(work.join("started"), "").map_err(|e| e.to_string())
            }),
            script_wait: Duration::from_secs(2),
            idle_poll: Duration::from_millis(20),
        }
    }

    fn check(&self) -> Result<(), String> {
        tools::check(&self.app, &self.updater())
    }

    fn questions(&self) -> Vec<(String, String, Vec<String>)> {
        let calls = self.host.calls().into_iter();
        calls
            .filter_map(|call| match call {
                Call::Ask(title, text, buttons) => Some((title, text, buttons)),
                _ => None,
            })
            .collect()
    }
}

#[test]
fn setup_installs_are_asked_first_and_the_file_is_fetched_once() {
    let setup = setup("tools-update-setup");
    write(&setup.install, "uninstall.exe", "");
    write(&setup.install, "resources/upn-manifest.txt", "");
    let name = "Upscayl-Next-Setup-3.1.0.exe";
    setup.release("3.1.0", name, b"new setup");
    setup
        .app
        .store
        .set_ui(Some("language"), Some("\"ja\""))
        .unwrap();

    // Release notes, then later.
    setup.host.answer_ask(1);
    setup.host.answer_ask(2);
    setup.check().unwrap();
    let asked = setup.questions();
    assert_eq!(asked.len(), 2);
    assert_eq!(asked[0].0, "Upscayl-Next の更新");
    assert!(asked[0].1.contains("3.1.0"));
    assert!(setup
        .host
        .calls()
        .contains(&Call::OpenUrl(format!("{RELEASES}/tag/v3.1.0"))));
    assert!(setup.started.lock().unwrap().is_empty());
    assert!(!setup.host.calls().contains(&Call::Exit));

    setup.host.answer_ask(0);
    setup.check().unwrap();
    let file = setup.app.paths.data.join("updates").join(name);
    assert_eq!(setup.started.lock().unwrap().as_slice(), [file]);
    assert!(setup.host.calls().contains(&Call::Exit));
    let asked = setup.fake.asked.lock().unwrap();
    assert_eq!(asked.iter().filter(|u| u.ends_with(name)).count(), 1);
}

#[test]
fn a_changed_download_is_not_started_and_nothing_old_is_offered() {
    let setup = setup("tools-update-bad");
    write(&setup.install, "uninstall.exe", "");
    write(&setup.install, "resources/upn-manifest.txt", "");
    let name = "Upscayl-Next-Setup-3.1.0.exe";
    setup.release("3.1.0", name, b"new setup");
    setup
        .fake
        .file(&format!("{RELEASES}/download/v3.1.0/{name}"), "other");
    assert!(setup.check().unwrap_err().contains("damaged"));
    assert!(setup.questions().is_empty());

    setup.release("3.0.0", "x", b"x");
    setup.check().unwrap();
    assert!(setup.questions().is_empty());
    setup
        .app
        .store
        .set_ui(Some("autoUpdate"), Some("false"))
        .unwrap();
    setup.fake.asked.lock().unwrap().clear();
    setup.check().unwrap();
    assert!(setup.fake.asked.lock().unwrap().is_empty());
}

#[test]
fn portable_copies_only_get_the_download_page() {
    let setup = setup("tools-update-portable");
    setup.release("3.1.0", "x", b"x");
    setup.host.answer_ask(0);
    setup.check().unwrap();
    assert_eq!(setup.questions()[0].2, ["Open download page", "Later"]);
    assert!(setup
        .host
        .calls()
        .contains(&Call::OpenUrl(format!("{RELEASES}/tag/v3.1.0"))));
    assert!(!setup.app.paths.data.join("updates").exists());
}

/// A ZIP made by the tar of Windows, as the updater unpacks it.
#[cfg(windows)]
fn zip(folder: &Path, files: &[(&str, &str)]) -> Vec<u8> {
    let content = folder.join("zip-content");
    let _ = std::fs::remove_dir_all(&content);
    for (name, text) in files {
        write(&content, name, text);
    }
    let zip = folder.join("package.zip");
    let tar = upn_core::process::system_tool("tar.exe");
    let mut command = std::process::Command::new(tar);
    command
        .args(["-a", "-cf"])
        .arg(&zip)
        .arg("-C")
        .arg(&content);
    for entry in std::fs::read_dir(&content).unwrap() {
        command.arg(entry.unwrap().file_name());
    }
    assert!(command.status().unwrap().success());
    std::fs::read(zip).unwrap()
}

#[cfg(windows)]
#[test]
fn folder_installs_are_staged_listed_and_handed_to_the_script() {
    let setup = setup("tools-update-folder");
    write(
        &setup.install,
        "install.json",
        "\u{feff}{\"version\":\"3.0.0\",\"backendInstalled\":true}",
    );
    write(&setup.install, "uninstall-files.txt", "\u{feff}old.dll\r\n");
    let name = "Upscayl-Next-Setup-3.1.0.zip";
    // Without the list of its files the package is refused.
    let broken = zip(setup.folder.path(), &[("app.exe", "new")]);
    setup.release("3.1.0", name, &broken);
    setup.host.answer_ask(0);
    let error = setup.check().unwrap_err();
    assert!(error.contains("incomplete"), "{error}");
    assert!(!setup.install.join(".update").exists());
    assert!(!setup.host.calls().contains(&Call::Exit));

    let good = zip(
        setup.folder.path(),
        &[
            ("app.exe", "new"),
            ("resources/upn-manifest.txt", "app.exe"),
        ],
    );
    setup.release("3.1.0", name, &good);
    setup.host.answer_ask(0);
    setup.check().unwrap();
    assert!(setup.host.calls().contains(&Call::Exit));
    assert_eq!(
        read(&setup.install, "uninstall-files.txt").unwrap(),
        "\u{feff}app.exe\r\nold.dll\r\nresources\\upn-manifest.txt\r\n"
    );
    let info = read(&setup.install, ".update/new/install.json").unwrap();
    let info: serde_json::Value = serde_json::from_str(&info).unwrap();
    assert_eq!(info["version"], json!("3.1.0"));
    assert_eq!(info["backendInstalled"], json!(true));
    let script = setup.started.lock().unwrap()[0].clone();
    let script = std::fs::read_to_string(script).unwrap();
    assert!(script.starts_with('\u{feff}') && script.contains("it''s my app"));
    assert!(!script.contains("@@"));
}

/// Checked on the text; the test with Windows PowerShell does not start anything.
#[test]
fn a_failed_update_starts_the_old_version_and_says_so() {
    let script = tools::update_script(&tools::UpdateScript {
        install_dir: Path::new("i"),
        stage_dir: Path::new("s"),
        backup_dir: Path::new("b"),
        work_dir: Path::new("w"),
        exe_name: "e.exe",
        version: "1",
        app_pid: 1,
        log_path: Path::new("l"),
        wait_seconds: 2,
        launch: true,
        failure_message: Some("did not work"),
    });
    let at = |part: &str| script.find(part).unwrap_or_else(|| panic!("{part}"));
    // The app waits for this file, so it must come before the script waits.
    assert!(at("started") < at("Wait-Process"));
    // After the restore, whether it failed or not.
    assert!(at("Move-Retry $step.Backup $step.Target") < at("Start-Process -FilePath $exe"));
    assert!(script.contains("if ($failed)") && script.contains("did not work"));
}

/// Run the update script with Windows PowerShell on folders of the test. It only
/// reads the registry: no entry points at this folder.
#[cfg(windows)]
fn run_script(name: &str, lock: bool) -> (PathBuf, String, TempFolder) {
    let root = TempFolder::new(name);
    let install = root.path().join("it's my app 日本語");
    let work = install.join(".update");
    write(&install, "app.txt", "old");
    write(&install, "resources/z.asar", "old");
    write(&install, "resources/native/.venv/keep.txt", "mine");
    write(&work, "new/app.txt", "new");
    write(&work, "new/resources/z.asar", "new");
    write(&work, "new/resources/added [1].bin", "new");
    let log = root.path().join("update.log");
    let script = root.path().join("update.ps1");
    let text = tools::update_script(&tools::UpdateScript {
        install_dir: &install,
        stage_dir: &work.join("new"),
        backup_dir: &work.join("old"),
        work_dir: &work,
        exe_name: "app.txt",
        version: "9.9.9",
        app_pid: 2_147_483_600,
        log_path: &log,
        wait_seconds: 2,
        launch: false,
        failure_message: None,
    });
    std::fs::write(&script, format!("\u{feff}{text}")).unwrap();
    // Held open without sharing deletion, which keeps it from being moved.
    let held = lock.then(|| {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(install.join("resources/z.asar"))
            .unwrap()
    });
    let powershell = upn_core::process::system_tool("WindowsPowerShell\\v1.0\\powershell.exe");
    let status = std::process::Command::new(powershell)
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(&script)
        // The one of PowerShell 7 does not fit Windows PowerShell.
        .env_remove("PSModulePath")
        .status()
        .unwrap();
    assert!(status.success());
    drop(held);
    let log = std::fs::read_to_string(log).unwrap();
    (install, log, root)
}

#[cfg(windows)]
#[test]
fn the_script_replaces_the_app_files_and_keeps_everything_else() {
    let (install, log, _root) = run_script("tools-script", false);
    assert!(log.contains("Updated to 9.9.9"), "{log}");
    for name in ["app.txt", "resources/z.asar", "resources/added [1].bin"] {
        assert_eq!(read(&install, name).as_deref(), Some("new"), "{name}");
    }
    assert_eq!(
        read(&install, "resources/native/.venv/keep.txt").as_deref(),
        Some("mine")
    );
    assert!(!install.join(".update").exists());
}

#[cfg(windows)]
#[test]
fn a_failed_update_restores_the_previous_version_completely() {
    let (install, log, _root) = run_script("tools-script-locked", true);
    assert!(log.contains("Update failed"), "{log}");
    assert_eq!(read(&install, "app.txt").as_deref(), Some("old"));
    assert_eq!(read(&install, "resources/z.asar").as_deref(), Some("old"));
    assert_eq!(read(&install, "resources/added [1].bin"), None);
    assert!(!install.join(".update").exists());
}

#[test]
fn the_clean_up_removes_only_listed_files_inside_the_folder() {
    let setup = setup("tools-cleanup");
    let install = &setup.install;
    let root = setup.folder.path();
    let local = root.join("local");
    write(&local, "upscayl-next-updater/pending.exe", "old");
    write(&setup.app.paths.data, "updates/old.zip", "old");
    write(root, "outside.txt", "keep");
    for name in [
        "app.exe",
        "vulkan-1.dll",
        "locales/en.pak",
        "resources/elevate.exe",
        "resources/app.asar",
        "resources/mine.txt",
        "resources/native/.venv/pyvenv.cfg",
        "my photo.png",
        "uninstall.ps1",
    ] {
        write(install, name, "x");
    }
    let manifest = "app.exe\r\nresources\\upn-manifest.txt\r\nResources\\App.asar\r\n";
    let legacy = [
        "vulkan-1.dll",
        "locales\\en.pak",
        "resources\\elevate.exe",
        "resources\\app.asar",
        "resources\\native\\.venv\\pyvenv.cfg",
        "uninstall.ps1",
        "app.exe",
        "..\\outside.txt",
        "resources\\..\\..\\outside.txt",
        "\\outside.txt",
        "locales",
        "gone.dll",
    ];
    let outside = root.join("outside.txt");
    let mut legacy = legacy.join("\r\n");
    legacy.push_str(&format!("\r\n{}\r\n", outside.display()));
    write(install, "resources/legacy-electron-files.txt", &legacy);
    // What the Setup of version 2 wrote can name files that the fixed list
    // does not, and the failed start of its updater left a file behind.
    write(install, "resources/sharp-nested.dll", "x");
    write(
        install,
        "resources/uninstall-manifest.txt",
        "resources\\sharp-nested.dll\r\n",
    );
    write(install, ".update${UPDATE_STARTED_NAME}", "");

    // Without the list of this version nothing is known, so nothing happens.
    tools::cleanup(&setup.app, install, false, Some(&local));
    assert!(install.join("vulkan-1.dll").exists());
    write(install, "resources/upn-manifest.txt", manifest);
    tools::cleanup(&setup.app, install, false, Some(&local));

    for name in [
        "vulkan-1.dll",
        "locales",
        "resources/elevate.exe",
        "resources/sharp-nested.dll",
        ".update${UPDATE_STARTED_NAME}",
    ] {
        assert!(!install.join(name).exists(), "{name}");
    }
    for name in [
        "app.exe",
        "resources/app.asar",
        "resources/mine.txt",
        "resources/native/.venv/pyvenv.cfg",
        "my photo.png",
        "uninstall.ps1",
    ] {
        assert!(install.join(name).exists(), "{name}");
    }
    assert_eq!(read(root, "outside.txt").as_deref(), Some("keep"));
    assert!(!local.join("upscayl-next-updater").exists());
    assert!(!setup.app.paths.data.join("updates").exists());
    // Once per version.
    write(install, "vulkan-1.dll", "x");
    tools::cleanup(&setup.app, install, false, Some(&local));
    assert!(install.join("vulkan-1.dll").exists());
}
