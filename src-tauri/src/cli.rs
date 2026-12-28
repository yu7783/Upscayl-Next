//! `--cli`: the command line, without a window.

pub fn run(args: &[String]) -> i32 {
    #[cfg(windows)]
    crate::system::attach_to_parent_console();
    let cwd = std::env::current_dir().unwrap_or_default();
    upn_cli::run(args, &cwd)
}
