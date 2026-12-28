//! `upscayl-next-cli`, the command line on its own, for development. Not named
//! "upscayl-next": on Windows that is the file of the app in the same folder.

fn main() {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let cwd = std::env::current_dir().unwrap_or_default();
    std::process::exit(upn_cli::run(&args, &cwd));
}
