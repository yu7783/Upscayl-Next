//! The window and the life of the program.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use serde_json::json;
use tauri::webview::{NewWindowResponse, PageLoadEvent};
use tauri::window::Color;
use tauri::{
    AppHandle, DragDropEvent, Emitter, Manager, RunEvent, Url, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, WindowEvent,
};
use upn_core::{App, Paths};

use crate::commands;
use crate::host::ShellHost;
use crate::logfile::LogFile;

pub const MAIN: &str = "main";

/// Set once the program is on its way out.
static CLOSING: AtomicBool = AtomicBool::new(false);

pub fn main_window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window(MAIN)
}

/// Only web and mail links go to the system: other kinds can start programs.
pub fn open_in_browser(url: &Url) {
    if matches!(url.scheme(), "https" | "http" | "mailto") {
        let _ = tauri_plugin_opener::open_url(url.as_str(), None::<&str>);
    }
}

fn is_the_app(url: &Url) -> bool {
    url.scheme() == "tauri" || url.host_str() == Some("tauri.localhost")
}

/// Hides the window at once, stops the jobs, then ends the program.
pub fn shut_down(app: &AppHandle) {
    if CLOSING.swap(true, Ordering::SeqCst) {
        return;
    }
    if let Some(window) = main_window(app) {
        let _ = window.hide();
    }
    if let Some(log) = app.try_state::<Arc<LogFile>>() {
        log.write("quit");
    }
    let app = app.clone();
    // Not on the window thread: jobs may still be talking to the window.
    std::thread::spawn(move || {
        if let Some(core) = app.try_state::<Arc<App>>() {
            core.quit();
        }
        app.exit(0);
    });
}

pub fn run(args: Vec<String>) {
    let cwd = std::env::current_dir().unwrap_or_default();
    let paths = Paths::detect();
    let _ = std::fs::create_dir_all(&paths.data);

    let result = tauri::Builder::default()
        // First, so that a second start does nothing but hand over its files.
        .plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
            // A window that is closing stays hidden.
            if CLOSING.load(Ordering::SeqCst) {
                return;
            }
            if let Some(window) = main_window(app) {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
            if let Some(core) = app.try_state::<Arc<App>>() {
                core.opened(&args, Path::new(&cwd));
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .invoke_handler(tauri::generate_handler![
            commands::ipc_invoke,
            commands::ipc_send,
            commands::system_info,
            commands::open_external,
            commands::page_log,
            commands::save_text_file,
        ])
        .setup(move |app| {
            start(app.handle(), paths, &args, &cwd)?;
            Ok(())
        })
        .build(tauri::generate_context!());

    match result {
        Ok(app) => app.run(|app, event| {
            if let RunEvent::Exit = event {
                // Ways out that did not come through `shut_down`.
                if !CLOSING.swap(true, Ordering::SeqCst) {
                    if let Some(core) = app.try_state::<Arc<App>>() {
                        core.quit();
                    }
                }
            }
        }),
        Err(error) => {
            LogFile::open(&Paths::detect().data).write(&format!("cannot start: {error}"));
            std::process::exit(1);
        }
    }
}

fn start(app: &AppHandle, paths: Paths, args: &[String], cwd: &Path) -> tauri::Result<()> {
    let log = Arc::new(LogFile::open(&paths.data));
    log.write(&format!(
        "Upscayl-Next {} from {}",
        app.package_info().version,
        paths.exe.display()
    ));
    let panics = log.clone();
    let report = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        panics.write(&panic.to_string());
        report(panic);
    }));

    let data: PathBuf = paths.data.clone();
    let host = Arc::new(ShellHost {
        app: app.clone(),
        log: log.clone(),
    });
    let core = App::new(host, paths);
    app.manage(log.clone());
    app.manage(core.clone());
    core.opened(args, cwd);
    // Explorer starts the app inside the user's folder, where Windows would
    // look for libraries and programs. Only after the arguments are resolved.
    if let Err(error) = std::env::set_current_dir(&data) {
        log.write(&format!("cannot enter the data folder: {error}"));
    }
    create_window(app, &data, log)
}

fn create_window(app: &AppHandle, data: &Path, log: Arc<LogFile>) -> tauri::Result<()> {
    let release = !cfg!(debug_assertions);
    let mut builder = WebviewWindowBuilder::new(app, MAIN, WebviewUrl::default());
    if release {
        // Version 2 had none either.
        builder = builder.initialization_script(
            "addEventListener('contextmenu', (event) => event.preventDefault())",
        );
    }
    let window = builder
        // No keys that reload or zoom the page in the middle of a job.
        .browser_accelerator_keys(!release)
        .title("Upscayl-Next")
        .inner_size(1300.0, 940.0)
        .min_inner_size(600.0, 500.0)
        .background_color(Color(0x17, 0x17, 0x17, 0xff))
        .visible(false)
        .data_directory(data.join("webview"))
        .on_navigation(|url| {
            if is_the_app(url) {
                return true;
            }
            open_in_browser(url);
            false
        })
        .on_new_window(|url, _| {
            open_in_browser(&url);
            NewWindowResponse::Deny
        })
        // Shown when the page is there, not as an empty frame.
        .on_page_load(move |window, payload| {
            if payload.event() == PageLoadEvent::Finished {
                log.write("page loaded");
                if !CLOSING.load(Ordering::SeqCst) {
                    let _ = window.show();
                    // Clean up after an update and look for a newer version.
                    if let Some(core) = window.try_state::<Arc<App>>() {
                        upn_core::tools::page_loaded(&core);
                    }
                }
            }
        })
        .build()?;

    let app = app.clone();
    window.on_window_event(move |event| match event {
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            shut_down(&app);
        }
        WindowEvent::DragDrop(DragDropEvent::Drop { paths, .. }) => dropped(&app, paths),
        _ => {}
    });
    Ok(())
}

/// The page cannot learn the paths of dropped files by itself.
fn dropped(app: &AppHandle, paths: &[PathBuf]) {
    let items: Vec<_> = paths
        .iter()
        .map(|path| {
            let folder = path.is_dir();
            if !folder {
                let _ = app.asset_protocol_scope().allow_file(path);
            }
            json!({ "path": path.to_string_lossy(), "isFolder": folder })
        })
        .collect();
    let _ = app.emit_to(MAIN, "upn-drop", items);
}
