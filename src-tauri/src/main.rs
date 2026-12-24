//! The window of Upscayl-Next. All it does is carry calls and events between
//! the page and `upn-core`, and give the core the things only a window has.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
// The program is called Upscayl-Next.exe, as in version 2.
#![allow(non_snake_case)]

mod cli;
mod commands;
mod host;
mod logfile;
mod shell;
#[cfg(windows)]
mod system;

fn main() {
    let args: Vec<String> = std::env::args_os()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    #[cfg(windows)]
    system::load_vulkan_from_system();
    // Before anything that needs WebView2 or takes the single instance lock.
    if let Some(at) = args.iter().position(|arg| arg == "--cli") {
        std::process::exit(cli::run(&args[at + 1..]));
    }
    #[cfg(windows)]
    if !system::webview_is_installed() {
        std::process::exit(1);
    }
    shell::run(args);
}
