//! Updating the app from its GitHub releases, as version 2 did: latest.yml says
//! what is new, SHA256SUMS.txt what the files must be, and the user is asked
//! before anything is replaced.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::download::{self, Web};
use super::script::{iso_time, launcher_args, update_script, UpdateScript};
use crate::jobs::JobKind;
use crate::process;
use crate::App;

const RELEASES: &str = "https://github.com/yu7783/Upscayl-Next/releases";
const INSTALL_INFO: &str = "install.json";
pub(super) const FILE_LIST: &str = "uninstall-files.txt";
const UNINSTALLER: &str = "uninstall.exe";
const WORK_DIR: &str = ".update";

struct Texts {
    title: &'static str,
    ready: &'static str,
    ready_detail: &'static str,
    available: &'static str,
    available_detail: &'static str,
    install: &'static str,
    later: &'static str,
    notes: &'static str,
    open: &'static str,
    failed: &'static str,
}

const EN: Texts = Texts {
    title: "Upscayl-Next Update",
    ready: "Upscayl-Next {v} is ready to install.",
    ready_detail: "The app closes, installs the update and starts again.",
    available: "Upscayl-Next {v} is available.",
    available_detail:
        "This copy cannot update itself. Please download the new version from the release page.",
    install: "Install and restart",
    later: "Later",
    notes: "Release notes",
    open: "Open download page",
    failed: "Upscayl-Next {v} could not be installed. You can keep using the current version.",
};

const JA: Texts = Texts {
    title: "Upscayl-Next の更新",
    ready: "Upscayl-Next {v} をインストールする準備ができました。",
    ready_detail: "アプリを終了して更新をインストールし、もう一度起動します。",
    available: "Upscayl-Next {v} が公開されています。",
    available_detail:
        "この環境では自動で更新できません。リリースページから新しいバージョンをダウンロードしてください。",
    install: "更新して再起動",
    later: "あとで",
    notes: "リリースノート",
    open: "ダウンロードページを開く",
    failed:
        "Upscayl-Next {v} をインストールできませんでした。現在のバージョンを引き続きご利用いただけます。",
};

fn texts(app: &App) -> &'static Texts {
    if app.store.language() == "ja" {
        &JA
    } else {
        &EN
    }
}

/// How this copy was installed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallKind {
    /// By Setup.exe, which also updates it.
    Setup,
    /// By the downloader of version 2, which recorded its files.
    Folder,
    /// Unpacked by hand; updated by the user.
    Portable,
}

/// `registered` says that the uninstall entry of Setup points at this folder,
/// which decides for a folder install that Setup was run over.
pub fn install_kind(folder: &Path, registered: bool) -> InstallKind {
    let has = |name: &str| folder.join(name).is_file();
    let listed = has(INSTALL_INFO) && has(FILE_LIST);
    let setup = has(UNINSTALLER) && has("resources/upn-manifest.txt");
    if setup && (!has(INSTALL_INFO) || registered) {
        InstallKind::Setup
    } else if listed {
        InstallKind::Folder
    } else {
        InstallKind::Portable
    }
}

/// The hash of `name` in the text of a SHA256SUMS.txt.
pub fn find_checksum(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let (hash, rest) = line.trim().split_once(char::is_whitespace)?;
        let file = rest.trim_start();
        let file = file.strip_prefix('*').unwrap_or(file);
        (hash.len() == 64
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
            && file.eq_ignore_ascii_case(name))
        .then(|| hash.to_ascii_lowercase())
    })
}

/// Files of earlier versions stay listed, so that uninstalling removes them too.
pub fn merge_file_lists(previous: &str, files: &[String]) -> Vec<String> {
    let mut all: Vec<String> = previous
        .trim_start_matches('\u{feff}')
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .chain(files.iter().cloned())
        .collect();
    all.sort();
    all.dedup();
    all
}

/// The version of a latest.yml, if it is one that may go into names and URLs.
fn version_of(yaml: &str) -> Option<String> {
    let line = yaml.lines().find_map(|l| l.strip_prefix("version:"))?;
    let version = line.trim().trim_matches(['\'', '"']);
    let safe = version
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
    (safe && numbers(version).is_some()).then(|| version.to_string())
}

fn numbers(version: &str) -> Option<[u64; 3]> {
    let main = version.split(['-', '+']).next()?;
    let mut parts = main.split('.').map(|part| part.parse().ok());
    let found = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(found)
}

/// Whether `latest` comes after `current`, by the rules of semantic versions.
pub fn newer(current: &str, latest: &str) -> bool {
    let (Some(a), Some(b)) = (numbers(current), numbers(latest)) else {
        return false;
    };
    let pre = |v: &str| {
        v.split('+')
            .next()
            .and_then(|v| v.split_once('-'))
            .map(|(_, p)| {
                // Numbers compare as numbers and come before words.
                p.split('.')
                    .map(|id| match id.parse::<u64>() {
                        Ok(n) => (0, n, String::new()),
                        Err(_) => (1, 0, id.to_string()),
                    })
                    .collect::<Vec<_>>()
            })
    };
    b > a
        || (a == b
            && match (pre(current), pre(latest)) {
                (Some(_), None) => true,
                (Some(old), Some(new)) => new > old,
                _ => false,
            })
}

/// A file of the release, as text.
fn fetch_text(app: &App, web: &Web, url: &str) -> Result<String, String> {
    let mut bytes = Vec::new();
    download::receive(
        web,
        url,
        Duration::from_secs(60),
        &|| app.quitting.load(Ordering::SeqCst),
        &mut |data, _| {
            bytes.extend_from_slice(data);
            if bytes.len() > 1 << 20 {
                return Err(format!("Too large: {url}"));
            }
            Ok(())
        },
    )?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

type Start = Box<dyn Fn(&Path) -> Result<(), String>>;

/// What the update works with; tests answer for GitHub and Windows.
pub struct Updater {
    /// The folder of the program.
    pub install: PathBuf,
    /// The running version.
    pub current: String,
    pub web: Web,
    pub registered: bool,
    /// Start Setup.exe.
    pub setup: Start,
    /// Start the update script in a PowerShell that outlives the app.
    pub script: Start,
    /// How long to wait for the script to say that it runs.
    pub script_wait: Duration,
    /// How often to look whether the jobs are done.
    pub idle_poll: Duration,
}

impl Updater {
    pub(super) fn real(app: &App) -> Updater {
        let install = app
            .paths
            .exe
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default();
        Updater {
            registered: super::windows::registered_folder(&install),
            install,
            current: env!("CARGO_PKG_VERSION").into(),
            web: super::models::web(app),
            setup: Box::new(super::windows::run_setup),
            script: Box::new(launch_script),
            script_wait: Duration::from_secs(30),
            idle_poll: Duration::from_secs(5),
        }
    }
}

fn launch_script(script: &Path) -> Result<(), String> {
    let powershell = process::system_tool("WindowsPowerShell\\v1.0\\powershell.exe");
    // Not `process::run`: that would put the script into the job object of the
    // app, which dies with the app.
    let status = process::command(&powershell)
        .args(launcher_args(&powershell, script))
        // Not the installation folder, which would then be in use.
        .current_dir(std::env::temp_dir())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map_err(|error| error.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("powershell.exe exited with {status}"))
    }
}

/// Restarting would cancel a job, so ask once everything is done. False when the
/// app is closing.
fn wait_until_idle(app: &App, poll: Duration) -> bool {
    while app.jobs.has_active(JobKind::Interactive) || app.jobs.has_active(JobKind::Queue) {
        if app.quitting.load(Ordering::SeqCst) {
            return false;
        }
        std::thread::sleep(poll);
    }
    !app.quitting.load(Ordering::SeqCst)
}

fn ask_to_install(app: &App, updater: &Updater, version: &str) -> bool {
    if !wait_until_idle(app, updater.idle_poll) {
        return false;
    }
    let text = texts(app);
    let message = format!(
        "{}\n\n{}",
        text.ready.replace("{v}", version),
        text.ready_detail
    );
    loop {
        // The last button is also what closing the box means.
        let buttons = [text.install, text.notes, text.later];
        match app.host().ask(text.title, &message, &buttons) {
            0 => return true,
            1 => app.host().open_url(&format!("{RELEASES}/tag/v{version}")),
            _ => {
                app.log("🚫 Update postponed");
                return false;
            }
        }
    }
}

fn offer_download_page(app: &App, updater: &Updater, version: &str) {
    if !wait_until_idle(app, updater.idle_poll) {
        return;
    }
    let text = texts(app);
    let message = format!(
        "{}\n\n{}",
        text.available.replace("{v}", version),
        text.available_detail
    );
    if app
        .host()
        .ask(text.title, &message, &[text.open, text.later])
        == 0
    {
        app.host().open_url(&format!("{RELEASES}/tag/v{version}"));
    }
}

fn file_hash(path: &Path) -> Option<String> {
    use sha2::{Digest, Sha256};
    let mut file = std::fs::File::open(path).ok()?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 1 << 16];
    loop {
        match std::io::Read::read(&mut file, &mut buffer).ok()? {
            0 => return Some(download::hex(&hash.finalize())),
            read => hash.update(&buffer[..read]),
        }
    }
}

/// The release file `name` in the data folder, verified. Downloaded once:
/// declining an update must not fetch it again every start.
fn package(
    app: &App,
    updater: &Updater,
    version: &str,
    name: &str,
) -> Result<(PathBuf, String), String> {
    let base = format!("{RELEASES}/download/v{version}");
    let sums = fetch_text(app, &updater.web, &format!("{base}/SHA256SUMS.txt"))?;
    let sha256 =
        find_checksum(&sums, name).ok_or_else(|| format!("No checksum published for {name}"))?;
    let folder = app.paths.data.join("updates");
    let file = folder.join(name);
    ensure(app, updater, &format!("{base}/{name}"), &file, &sha256)?;
    Ok((file, sha256))
}

/// Keep the cached file only while it matches the published checksum.
fn ensure(
    app: &App,
    updater: &Updater,
    url: &str,
    file: &Path,
    sha256: &str,
) -> Result<(), String> {
    if file.exists() {
        if file_hash(file).as_deref() == Some(sha256) {
            return Ok(());
        }
        app.log("⚠️ The downloaded update is damaged, downloading it again");
    }
    let folder = file.parent().unwrap_or(file);
    let _ = std::fs::remove_dir_all(folder);
    std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    app.log(&format!("⬇️ Downloading {url}"));
    download::download_from(&updater.web, url, file, sha256, &mut |_, _| {}, &|| {
        app.quitting.load(Ordering::SeqCst)
    })
}

fn can_write(folder: &Path) -> bool {
    let probe = folder.join(format!(".write-test-{}", std::process::id()));
    let written = std::fs::write(&probe, "").is_ok();
    let _ = std::fs::remove_file(probe);
    written
}

/// Relative paths with `\`, as the file lists write them.
fn list_files(folder: &Path, prefix: &str, files: &mut Vec<String>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
        if entry.file_type()?.is_dir() {
            list_files(&entry.path(), &format!("{name}\\"), files)?;
        } else {
            files.push(name);
        }
    }
    Ok(())
}

/// Not with the tar of Windows: it cannot open folders whose names have
/// characters outside the code page of the system.
fn unpack(zip: &Path, to: &Path) -> Result<(), String> {
    let unpack = || -> zip::result::ZipResult<()> {
        let mut archive = zip::ZipArchive::new(std::fs::File::open(zip)?)?;
        for index in 0..archive.len() {
            let mut entry = archive.by_index(index)?;
            // None for names that lead out of the folder.
            let Some(name) = entry.enclosed_name() else {
                return Err(zip::result::ZipError::InvalidArchive("unsafe name".into()));
            };
            let target = to.join(name);
            if entry.is_dir() {
                std::fs::create_dir_all(&target)?;
                continue;
            }
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            // Reading to the end also checks the CRC.
            std::io::copy(&mut entry, &mut std::fs::File::create(&target)?)?;
        }
        Ok(())
    };
    unpack().map_err(|error| format!("The package could not be unpacked: {error}"))
}

/// Stage the files of the ZIP inside the installation folder, so that they are
/// renamed instead of copied, and start the script that moves them into place.
fn stage_and_start(
    app: &App,
    updater: &Updater,
    version: &str,
    zip: &Path,
    work: &Path,
) -> Result<(), String> {
    let text = |error: std::io::Error| error.to_string();
    let install = &updater.install;
    let stage = work.join("new");
    let _ = std::fs::remove_dir_all(work);
    std::fs::create_dir_all(&stage).map_err(text)?;
    unpack(zip, &stage)?;
    let exe_name = app
        .paths
        .exe
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    for required in [exe_name.as_str(), "resources/upn-manifest.txt"] {
        if !stage.join(required).is_file() {
            return Err(format!("The update package is incomplete: {required}"));
        }
    }
    // Listed before anything is replaced: an uninstall then finds all files.
    let mut files = Vec::new();
    list_files(&stage, "", &mut files).map_err(text)?;
    let list = install.join(FILE_LIST);
    let previous = std::fs::read_to_string(&list).map_err(text)?;
    let merged = merge_file_lists(&previous, &files).join("\r\n");
    std::fs::write(&list, format!("\u{feff}{merged}\r\n")).map_err(text)?;
    let info = std::fs::read_to_string(install.join(INSTALL_INFO)).map_err(text)?;
    let mut info: serde_json::Map<String, Value> =
        serde_json::from_str(info.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
    info.insert("version".into(), version.into());
    info.insert("updatedAt".into(), iso_time().into());
    info.insert("source".into(), format!("{RELEASES}/tag/v{version}").into());
    let info = serde_json::to_string_pretty(&info).map_err(|e| e.to_string())?;
    std::fs::write(stage.join(INSTALL_INFO), info).map_err(text)?;

    let script = app
        .paths
        .temp
        .join(format!("upscayl-next-update-{}.ps1", std::process::id()));
    let content = update_script(&UpdateScript {
        install_dir: install,
        stage_dir: &stage,
        backup_dir: &work.join("old"),
        work_dir: work,
        exe_name: &exe_name,
        version,
        app_pid: std::process::id(),
        log_path: &app.paths.data.join("update.log"),
        wait_seconds: 60,
        launch: true,
        failure_message: Some(&texts(app).failed.replace("{v}", version)),
    });
    std::fs::create_dir_all(&app.paths.temp).map_err(text)?;
    // Windows PowerShell 5.1 needs the BOM to read the file as UTF-8.
    std::fs::write(&script, format!("\u{feff}{content}")).map_err(text)?;
    (updater.script)(&script)?;
    let deadline = Instant::now() + updater.script_wait;
    while !work.join("started").exists() {
        if Instant::now() > deadline {
            return Err("The update did not start.".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

/// End the jobs, which kills their programs, and then the app.
fn leave(app: &App, version: &str) {
    app.log(&format!("🔄 Restarting to install {version}"));
    app.jobs.stop(JobKind::Interactive);
    app.jobs.stop(JobKind::Queue);
    app.host().exit();
}

/// Look for a newer version and offer to install it.
pub fn check(app: &App, updater: &Updater) -> Result<(), String> {
    if !app.store.auto_update() {
        app.log("🚀 Auto Update is disabled");
        return Ok(());
    }
    let latest = format!("{RELEASES}/latest/download/latest.yml");
    let yaml = fetch_text(app, &updater.web, &latest)?;
    let version = version_of(&yaml).ok_or("latest.yml has no version")?;
    if !newer(&updater.current, &version) {
        return Ok(());
    }
    app.log(&format!("🆕 Update available: {version}"));
    match install_kind(&updater.install, updater.registered) {
        InstallKind::Setup => {
            let name = format!("Upscayl-Next-Setup-{version}.exe");
            let (setup, sha256) = package(app, updater, &version, &name)?;
            if !ask_to_install(app, updater, &version) {
                return Ok(());
            }
            // The file was lying around while the dialog was open.
            if file_hash(&setup) != Some(sha256) {
                return Err("The downloaded update changed.".into());
            }
            (updater.setup)(&setup)?;
            leave(app, &version);
        }
        InstallKind::Folder if can_write(&updater.install) => {
            let name = format!("Upscayl-Next-Setup-{version}.zip");
            let (zip, sha256) = package(app, updater, &version, &name)?;
            if !ask_to_install(app, updater, &version) {
                return Ok(());
            }
            let work = updater.install.join(WORK_DIR);
            let url = format!("{RELEASES}/download/v{version}/{name}");
            let result = ensure(app, updater, &url, &zip, &sha256)
                .and_then(|()| stage_and_start(app, updater, &version, &zip, &work));
            if let Err(error) = result {
                let _ = std::fs::remove_dir_all(&work);
                let text = texts(app);
                app.host()
                    .message(text.title, &text.failed.replace("{v}", &version));
                return Err(error);
            }
            leave(app, &version);
        }
        _ => offer_download_page(app, updater, &version),
    }
    Ok(())
}
