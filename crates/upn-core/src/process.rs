//! Child processes: absolute programs only, no console window, both pipes
//! drained, killed with their job, and on Windows none survives the app.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{sync_channel, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::jobs::{lock, JobContext};
use crate::{Error, Result};

/// Characters of stderr that are kept for error texts, as in version 2.
const TAIL: usize = 800;
/// How long the pipes may stay open after the process ended, which happens when
/// a grandchild holds them.
const DRAIN: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(50);

/// A command for an absolute program path, without console window or input.
pub fn command(program: impl AsRef<Path>) -> Command {
    let mut command = Command::new(program.as_ref());
    command.stdin(Stdio::null());
    hide(&mut command, 0);
    command
}

#[cfg(windows)]
fn hide(command: &mut Command, flags: u32) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW | flags);
}

#[cfg(not(windows))]
fn hide(_command: &mut Command, _flags: u32) {}

fn require_absolute(command: &Command) -> Result<()> {
    let program = Path::new(command.get_program());
    // Windows would look for a bare name in the current folder first.
    if program.is_absolute() {
        Ok(())
    } else {
        Err(Error::Failed(format!(
            "not an absolute program path: {}",
            program.display()
        )))
    }
}

/// Spawn a child that ends with the app.
pub fn spawn(command: &mut Command) -> Result<Child> {
    require_absolute(command)?;
    // Linux refuses to run a file for a moment after it was written.
    let mut tries = 0;
    let child = loop {
        match command.spawn() {
            Err(error) if error.kind() == std::io::ErrorKind::ExecutableFileBusy && tries < 20 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(10));
            }
            result => break result,
        }
    }
    .map_err(|error| {
        let program = Path::new(command.get_program()).display();
        Error::Failed(format!("Could not start {program}: {error}"))
    })?;
    adopt(child.id());
    Ok(child)
}

/// Start a program that outlives the app, for the updater.
pub fn start_detached(command: &mut Command) -> Result<()> {
    require_absolute(command)?;
    command.stdout(Stdio::null()).stderr(Stdio::null());
    command.spawn()?;
    Ok(())
}

/// Put a process that was started elsewhere (FFmpeg of upn-media) into the job
/// object of the app. Its own children follow it. Does nothing outside Windows
/// or when Windows refuses.
pub fn adopt(pid: u32) {
    #[cfg(windows)]
    job_object::assign(pid);
    #[cfg(not(windows))]
    let _ = pid;
}

#[cfg(windows)]
mod job_object {
    use std::sync::OnceLock;

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_SET_QUOTA, PROCESS_TERMINATE,
    };

    /// Never closed: Windows closes it when the app ends, however it ends, and
    /// that kills everything in it.
    pub fn job() -> Option<HANDLE> {
        static JOB: OnceLock<usize> = OnceLock::new();
        let handle = *JOB.get_or_init(|| unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return 0;
            }
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let set = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_val(&limits) as u32,
            );
            if set == 0 {
                CloseHandle(job);
                return 0;
            }
            job as usize
        });
        (handle != 0).then_some(handle as HANDLE)
    }

    pub fn assign(pid: u32) {
        let Some(job) = job() else { return };
        unsafe {
            let process = OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, pid);
            if !process.is_null() {
                AssignProcessToJobObject(job, process);
                CloseHandle(process);
            }
        }
    }
}

#[derive(Debug)]
pub struct Captured {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl Captured {
    pub fn stdout_text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }

    pub fn stderr_text(&self) -> String {
        String::from_utf8_lossy(&self.stderr).into_owned()
    }
}

/// Run to the end and keep the output, at most `timeout` long.
pub fn run(mut command: Command, timeout: Duration, job: Option<&JobContext>) -> Result<Captured> {
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let status = drive(command, Some(timeout), job, &mut |is_error, bytes| {
        if is_error {
            stderr.extend_from_slice(bytes);
        } else {
            stdout.extend_from_slice(bytes);
        }
        true
    })?;
    Ok(Captured {
        status,
        stdout,
        stderr,
    })
}

#[derive(Debug)]
pub struct Streamed {
    pub status: ExitStatus,
    /// The end of stderr, for error texts.
    pub tail: String,
}

/// Run and hand every line of stderr to `line` while stdout is thrown away.
/// Lines end with `\n` or `\r` and come without it. When `line` returns false
/// the process is killed.
pub fn stream(
    mut command: Command,
    job: Option<&JobContext>,
    line: &mut dyn FnMut(&str) -> bool,
) -> Result<Streamed> {
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut pending = Vec::new();
    let mut tail = String::new();
    let mut go_on = true;
    let mut emit = |pending: &mut Vec<u8>, go_on: &mut bool| {
        if pending.is_empty() {
            return;
        }
        let text = String::from_utf8_lossy(pending).into_owned();
        pending.clear();
        tail.push_str(&text);
        tail.push('\n');
        let excess = tail.chars().count().saturating_sub(TAIL);
        if excess > 0 {
            tail = tail.chars().skip(excess).collect();
        }
        if *go_on {
            *go_on = line(&text);
        }
    };
    let status = drive(command, None, job, &mut |is_error, bytes| {
        if is_error {
            for &byte in bytes {
                if byte == b'\n' || byte == b'\r' {
                    emit(&mut pending, &mut go_on);
                } else if pending.len() < 4096 {
                    pending.push(byte);
                }
            }
        }
        go_on
    })?;
    emit(&mut pending, &mut go_on);
    Ok(Streamed { status, tail })
}

fn reader(
    pipe: Option<impl Read + Send + 'static>,
    is_error: bool,
    to: SyncSender<(bool, Vec<u8>)>,
) {
    let Some(mut pipe) = pipe else { return };
    std::thread::spawn(move || {
        let mut chunk = [0; 4096];
        loop {
            match pipe.read(&mut chunk) {
                Ok(0) => break,
                Ok(count) => {
                    if to.send((is_error, chunk[..count].to_vec())).is_err() {
                        break;
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
    });
}

fn drive(
    mut command: Command,
    timeout: Option<Duration>,
    job: Option<&JobContext>,
    output: &mut dyn FnMut(bool, &[u8]) -> bool,
) -> Result<ExitStatus> {
    if let Some(job) = job {
        job.check()?;
    }
    let mut child = spawn(&mut command)?;
    let (send, receive) = sync_channel(16);
    reader(child.stdout.take(), false, send.clone());
    reader(child.stderr.take(), true, send);
    let child = Arc::new(Mutex::new(child));
    let kill = {
        let child = child.clone();
        move || {
            // Fails only if the process has already ended.
            let _ = lock(&child).kill();
        }
    };
    let _tracked = job.map(|job| job.track(kill.clone()));

    let start = Instant::now();
    let mut ended: Option<(ExitStatus, Instant)> = None;
    let mut timed_out = false;
    loop {
        match receive.recv_timeout(POLL) {
            Ok((is_error, bytes)) => {
                if !output(is_error, &bytes) {
                    kill();
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if ended.is_none() {
            ended = lock(&child)
                .try_wait()?
                .map(|status| (status, Instant::now()));
        }
        if ended.is_some_and(|(_, when)| when.elapsed() > DRAIN) {
            break;
        }
        if ended.is_none() && !timed_out && timeout.is_some_and(|limit| start.elapsed() > limit) {
            timed_out = true;
            kill();
        }
    }
    let status = match ended {
        Some((status, _)) => status,
        // The pipes are closed; the process is about to end.
        None => loop {
            if let Some(status) = lock(&child).try_wait()? {
                break status;
            }
            if job.is_some_and(JobContext::stopped)
                || timeout.is_some_and(|limit| start.elapsed() > limit)
            {
                timed_out = !job.is_some_and(JobContext::stopped);
                kill();
            }
            std::thread::sleep(Duration::from_millis(5));
        },
    };
    if let Some(job) = job {
        job.check()?;
    }
    if timed_out {
        let program = Path::new(command.get_program()).display();
        return Err(Error::Failed(format!("{program} did not answer in time")));
    }
    Ok(status)
}

/// A drive or a network share. `\tool` alone would depend on the current drive.
fn is_full_path(value: &str) -> bool {
    if cfg!(windows) {
        let bytes = value.as_bytes();
        let slash = |i: usize| matches!(bytes.get(i), Some(b'\\' | b'/'));
        (bytes.first().is_some_and(u8::is_ascii_alphabetic)
            && bytes.get(1) == Some(&b':')
            && slash(2))
            || (slash(0) && slash(1))
    } else {
        Path::new(value).is_absolute()
    }
}

fn is_file(file: &Path) -> bool {
    match std::fs::metadata(file) {
        Ok(meta) => meta.is_file(),
        // The "app execution aliases" of the Microsoft Store cannot be stat'ed.
        Err(_) => {
            cfg!(windows)
                && std::fs::symlink_metadata(file)
                    .is_ok_and(|meta| meta.is_file() || meta.file_type().is_symlink())
        }
    }
}

fn is_runnable(file: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(file).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    is_file(file)
}

/// The absolute path of a program in PATH, or `name` itself when it already is
/// one. Never looks in the current folder.
pub fn find_executable(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    find_in(name, &path)
}

fn find_in(name: &str, path: &std::ffi::OsStr) -> Option<PathBuf> {
    if name.is_empty() {
        return None;
    }
    if is_full_path(name) {
        return is_file(Path::new(name)).then(|| PathBuf::from(name));
    }
    if name.contains(['/', '\\']) {
        return None;
    }
    let file = if cfg!(windows) && !name.to_ascii_lowercase().ends_with(".exe") {
        format!("{name}.exe")
    } else {
        name.to_string()
    };
    std::env::split_paths(path).find_map(|entry| {
        let entry = entry.to_string_lossy().trim().to_string();
        let folder = entry
            .strip_prefix('"')
            .and_then(|rest| rest.strip_suffix('"'))
            .unwrap_or(&entry);
        if !is_full_path(folder) {
            return None;
        }
        let candidate = Path::new(folder).join(&file);
        is_runnable(&candidate).then_some(candidate)
    })
}

/// A tool that ships with Windows, for example "reg.exe".
pub fn system_tool(name: &str) -> PathBuf {
    let root = std::env::var_os("SystemRoot")
        .filter(|root| !root.is_empty())
        .map_or_else(|| PathBuf::from("C:\\Windows"), PathBuf::from);
    root.join("System32").join(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::{JobKind, Jobs};
    use crate::testing::TempFolder;

    /// A shell that runs `script`, by its absolute path.
    fn shell(script: &str) -> Command {
        if cfg!(windows) {
            let mut shell = command(system_tool("cmd.exe"));
            shell.args(["/c", script]);
            shell
        } else {
            let mut shell = command("/bin/sh");
            shell.args(["-c", script]);
            shell
        }
    }

    #[test]
    fn findexecutable_only_uses_absolute_path_entries() {
        let folder = TempFolder::new("find");
        let name = if cfg!(windows) { "tool.exe" } else { "tool" };
        let file = folder.path().join(name);
        std::fs::write(&file, "x").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let path = |entries: &[&Path]| std::env::join_paths(entries).unwrap();
        let found = find_in("tool", &path(&[folder.path()]));
        assert_eq!(found, Some(file.clone()));
        // Relative entries and relative names would depend on the current folder.
        assert_eq!(
            find_in("tool", &path(&[Path::new("."), Path::new("")])),
            None
        );
        assert_eq!(find_in("./tool", &path(&[folder.path()])), None);
        assert_eq!(find_in("Cargo.toml", &path(&[Path::new(".")])), None);
        let full = file.to_str().unwrap();
        assert_eq!(find_in(full, &path(&[])), Some(file.clone()));
        assert!(system_tool("reg.exe").ends_with("System32/reg.exe"));
    }

    #[cfg(windows)]
    #[test]
    fn children_belong_to_the_job_object_of_the_app() {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::JobObjects::IsProcessInJob;
        use windows_sys::Win32::System::Threading::{
            OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        };

        let mut ping = command(system_tool("PING.EXE"));
        ping.args(["-n", "30", "127.0.0.1"]).stdout(Stdio::null());
        let mut child = spawn(&mut ping).unwrap();
        let job = job_object::job().unwrap();
        let mut inside = 0;
        // SAFETY: a handle that is closed again and a number that is filled.
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, child.id());
            assert!(!process.is_null());
            assert_ne!(IsProcessInJob(process, job, &mut inside), 0);
            CloseHandle(process);
        }
        child.kill().unwrap();
        child.wait().unwrap();
        assert_ne!(inside, 0);
    }

    #[test]
    fn a_bare_program_name_is_refused() {
        let result = run(command("cmd"), Duration::from_secs(1), None);
        assert!(matches!(result, Err(Error::Failed(text)) if text.contains("absolute")));
    }

    #[test]
    fn output_is_captured_and_lines_are_streamed() {
        let captured = run(
            shell("echo out& echo err 1>&2"),
            Duration::from_secs(20),
            None,
        );
        let captured = captured.unwrap();
        assert!(captured.status.success());
        assert_eq!(captured.stdout_text().trim(), "out");
        assert_eq!(captured.stderr_text().trim(), "err");

        let mut lines = Vec::new();
        let script = "echo one 1>&2&& echo two 1>&2";
        let result = stream(shell(script), None, &mut |line| {
            lines.push(line.trim().to_string());
            true
        })
        .unwrap();
        assert_eq!(lines, ["one", "two"]);
        assert!(result.tail.contains("two"));
    }

    #[test]
    fn a_slow_program_is_killed_at_the_limit_and_by_its_job() {
        let slow = || {
            if cfg!(windows) {
                let mut ping = command(system_tool("PING.EXE"));
                ping.args(["-n", "30", "127.0.0.1"]);
                ping
            } else {
                shell("exec sleep 30")
            }
        };
        let start = Instant::now();
        let result = run(slow(), Duration::from_millis(300), None);
        assert!(matches!(result, Err(Error::Failed(_))), "{result:?}");

        let jobs = Arc::new(Jobs::default());
        let job = jobs.start(JobKind::Interactive);
        let other = jobs.clone();
        let stopper = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            other.stop(JobKind::Interactive);
        });
        let result = run(slow(), Duration::from_secs(60), Some(&job));
        stopper.join().unwrap();
        assert!(matches!(result, Err(Error::Stopped)), "{result:?}");
        assert!(start.elapsed() < Duration::from_secs(15));
    }
}
