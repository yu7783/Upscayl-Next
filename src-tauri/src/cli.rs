//! `--cli`: the command line, without a window. The one place that will call
//! `upn-cli`.

pub fn run(_args: &[String]) -> i32 {
    #[cfg(windows)]
    crate::system::attach_to_parent_console();
    eprintln!("The command line is not available yet.");
    1
}
