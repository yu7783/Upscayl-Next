//! The command line of Upscayl-Next on top of `upn-core`: the flags, names,
//! skip rules, texts and exit codes of version 2 (docs/CLI.md).
//!
//! Exit codes: 0 done, 1 the run failed or was stopped, 2 wrong usage.

mod commands;
pub mod parser;

use std::fmt::Display;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use serde_json::Value;
use upn_core::host::{Host, PickRequest};
use upn_core::{channels, App, Paths};

use parser::{Args, Command};

/// A line on standard output. A closed pipe must not end the run.
fn say(line: impl Display) {
    let _ = writeln!(std::io::stdout(), "{line}");
}

/// A line on standard error.
fn complain(line: impl Display) {
    let _ = writeln!(std::io::stderr(), "{line}");
}

/// There is no window: only the warnings of a GIF job arrive as events.
struct Terminal;

impl Host for Terminal {
    fn event(&self, channel: &str, data: Value) {
        if channel == channels::UPSCAYL_WARNING {
            if let Some(text) = data.as_str() {
                complain(format_args!("Warning: {text}"));
            }
        }
    }
    fn taskbar(&self, _: Option<f64>) {}
    fn notify(&self, _: &str, _: &str) {}
    fn log(&self, _: &str) {}
    fn allow_file(&self, _: &Path) {}
    fn pick(&self, _: PickRequest) -> Vec<PathBuf> {
        Vec::new()
    }
    fn message(&self, title: &str, text: &str) {
        complain(format_args!("{title}: {text}"));
    }
    fn open_path(&self, _: &Path) {}
    fn reveal(&self, _: &Path) {}
    fn open_url(&self, _: &str) {}
    fn exit(&self) {}
}

/// Why a command ends with another code than 0.
enum Failure {
    /// Code 2, with the text for standard error.
    Usage(String),
    /// Code 1.
    Run(String),
}

impl From<upn_core::Error> for Failure {
    fn from(error: upn_core::Error) -> Failure {
        Failure::Run(error.to_string())
    }
}

impl From<std::io::Error> for Failure {
    fn from(error: std::io::Error) -> Failure {
        Failure::Run(error.to_string())
    }
}

/// Ctrl+C stops the jobs, which kills their programs; the command then returns
/// and removes what is half done.
fn stop_on_ctrl_c(app: &Arc<App>, interrupted: &Arc<AtomicBool>) {
    #[cfg(windows)]
    // SAFETY: no handler is passed. A parent can have switched Ctrl+C off.
    unsafe {
        windows_sys::Win32::System::Console::SetConsoleCtrlHandler(None, 0);
    }
    let app = Arc::downgrade(app);
    let interrupted = interrupted.clone();
    // Only one handler per process; a second run keeps the first.
    let _ = ctrlc::set_handler(move || {
        interrupted.store(true, Ordering::SeqCst);
        if let Some(app) = app.upgrade() {
            app.jobs.close();
        }
    });
}

/// Run one command line (without the program name and "--cli"). Relative paths
/// are taken from `cwd`. Returns the exit code.
pub fn run(args: &[String], cwd: &Path) -> i32 {
    let args = parser::parse(args);
    if !args.errors.is_empty() {
        for error in &args.errors {
            complain(format_args!("Error: {error}"));
        }
        return 2;
    }
    if matches!(args.command, Command::Video | Command::Blend) {
        let unsupported: Vec<&str> = [
            (args.face_restore, "--face-restore"),
            (args.double, "--double"),
        ]
        .into_iter()
        .filter_map(|(given, flag)| given.then_some(flag))
        .collect();
        if !unsupported.is_empty() {
            let name = if args.command == Command::Video {
                "video"
            } else {
                "blend"
            };
            complain(format_args!(
                "Error: {} cannot be used with \"{name}\".",
                unsupported.join(" and ")
            ));
            return 2;
        }
    }
    let version = env!("CARGO_PKG_VERSION");
    match args.command {
        Command::Help => say(parser::help(version)),
        Command::Version => say(format_args!("upscayl-next v{version} (Sirius)")),
        Command::Models => commands::models(args.search.as_deref()),
        _ => return work(&args, cwd),
    }
    0
}

/// The commands that need the core.
fn work(args: &Args, cwd: &Path) -> i32 {
    commands::use_environment(cwd);
    let app = App::new(Arc::new(Terminal), Paths::detect());
    let interrupted = Arc::new(AtomicBool::new(false));
    stop_on_ctrl_c(&app, &interrupted);
    let result = commands::run(&app, args, cwd);
    app.quit();
    if interrupted.load(Ordering::SeqCst) {
        complain("Stopped.");
        return 1;
    }
    match result {
        Ok(()) => 0,
        Err(Failure::Usage(text)) => {
            complain(text);
            2
        }
        Err(Failure::Run(text)) => {
            complain(text);
            1
        }
    }
}
