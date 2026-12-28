//! upscayl-bin and the Python backend, for what upn-engine cannot run. Both take
//! the same arguments and report on stderr; this module knows both.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

use crate::jobs::JobContext;
use crate::models::{name_scale, ModelSpec, Runtime};
use crate::output::resolve_path;
use crate::paths::Paths;
use crate::process::{self, find_executable};
use crate::types::ImageFormat;
use crate::upscale::Size;
use crate::{Error, Result};

pub const OUT_OF_MEMORY_MESSAGE: &str =
    "The GPU ran out of memory while upscaling (Vulkan allocation failed). \
     Try a smaller tile size in the settings, close other GPU-heavy apps, \
     or select a different GPU.";

pub const BACKEND_MISSING_MESSAGE: &str =
    "The AI backend for HAT/DAT/SUPIR and PyTorch/ONNX models is not installed. \
     On Windows, run “Upscayl-Next - Set up AI backend” from the Start menu. \
     From the source code, run `npm run native:setup`. See native/README.md.";

const NO_OUTPUT: &str = "The upscaler finished without creating an output file.";

const MEMORY_RETRIES: u32 = 6;
const RETRY_DELAY: Duration = Duration::from_millis(750);

/// The programs that the fallback runs, as found on this computer.
#[derive(Debug, Clone, Default)]
pub struct Tools {
    pub upscayl_bin: Option<PathBuf>,
    pub python: Option<PathBuf>,
    /// The folder of the Python backend.
    pub native_dir: PathBuf,
}

impl Tools {
    pub fn find(paths: &Paths) -> Tools {
        let name = format!("upscayl-bin{}", std::env::consts::EXE_SUFFIX);
        Tools {
            upscayl_bin: Some(paths.bin_dir().join(name)).filter(|path| path.is_file()),
            python: find_python(paths),
            native_dir: paths.native_dir(),
        }
    }

    pub fn native_entry(&self) -> PathBuf {
        self.native_dir.join("upscayl_native").join("__main__.py")
    }
}

/// `UPSCAYL_PYTHON`, the virtual environment of the setup script, then Python on
/// PATH. Always an absolute path.
pub fn find_python(paths: &Paths) -> Option<PathBuf> {
    if let Some(explicit) = std::env::var_os("UPSCAYL_PYTHON") {
        if let Some(found) = find_executable(explicit.to_string_lossy().trim()) {
            return Some(found);
        }
    }
    let mut venvs = vec![paths.native_dir().join(".venv")];
    if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|_| cfg!(windows)) {
        venvs.push(PathBuf::from(local).join("Upscayl-Next/native/.venv"));
    }
    venvs.push(paths.data.join("native-backend/venv"));
    let inside = if cfg!(windows) {
        "Scripts/python.exe"
    } else {
        "bin/python"
    };
    let found = venvs
        .iter()
        // An empty variable must not turn into the current folder.
        .filter(|venv| venv.is_absolute())
        .map(|venv| venv.join(inside))
        .find(|python| python.is_file());
    if let Some(found) = found {
        return Some(found);
    }
    let names: [&str; 2] = if cfg!(windows) {
        ["python", "py"]
    } else {
        ["python3", "python"]
    };
    names
        .iter()
        .filter_map(|n| find_executable(n))
        .find(|found| {
            // The Microsoft Store alias exists but does not run Python.
            let mut version = process::command(found);
            version.arg("--version");
            process::run(version, Duration::from_secs(10), None)
                .is_ok_and(|result| result.status.success())
        })
}

/// One run: a picture, or a folder of pictures into a folder.
#[derive(Debug, Clone)]
pub struct External {
    pub input: PathBuf,
    pub output: PathBuf,
    pub model: ModelSpec,
    pub format: ImageFormat,
    /// `Native` passes neither `-s` nor `-w`. A width wins over a scale.
    pub size: Size,
    pub compression: u32,
    /// 0 is automatic.
    pub tile: u32,
    pub tta: bool,
    /// The GPU id setting.
    pub gpu: String,
    /// "load:proc:save".
    pub threads: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event<'a> {
    /// Progress of the current picture, 0 to 100.
    Percent(f32),
    /// One picture of a folder is finished.
    Successful,
    Resizing,
    /// Out of GPU memory: starting again with this tile size.
    Retry {
        tile: u32,
    },
    /// A line of the program, for the log and for the page.
    Text(&'a str),
}

/// Whether output of the programs reports an error. File and model names are
/// printed as well and must not count, so a photo called "Error.png" can still
/// be upscaled.
pub fn is_upscaler_error(text: &str) -> bool {
    text.contains("Error: ") || text.split(['\n', '\r']).any(ends_with_failed)
}

/// "... failed", "... failed -2." and the like.
fn ends_with_failed(line: &str) -> bool {
    let mut rest = line.trim_end();
    rest = rest.strip_suffix(['.', '!']).unwrap_or(rest);
    let digits = rest.trim_end_matches(|c: char| c.is_ascii_digit());
    if digits.len() < rest.len() {
        let number = digits.strip_suffix('-').unwrap_or(digits);
        let word = number.trim_end();
        if word.len() == number.len() {
            return false;
        }
        rest = word;
    }
    let Some(before) = rest.strip_suffix("failed") else {
        return false;
    };
    before
        .chars()
        .next_back()
        .is_some_and(|c| c.is_whitespace() || c.is_ascii_alphanumeric() || c == '_')
}

/// Whether the output reports that the GPU had not enough memory.
pub fn is_memory_error(text: &str) -> bool {
    const PATTERNS: [&str; 13] = [
        "allocatememory failed",
        "allocatedmemory failed",
        "allocate memory failed",
        "allocated memory failed",
        "vk::systemerror",
        "vk::outofdevicememoryerror",
        "vk_error_out_of_device_memory",
        "vk_error_out_of_host_memory",
        "out of device memory",
        "failed to allocate device memory",
        "failed to allocate memory",
        "cuda out of memory",
        "outofmemoryerror",
    ];
    let text = text.to_lowercase();
    PATTERNS.iter().any(|pattern| text.contains(pattern))
}

/// The next smaller tile size after running out of memory, or none when the
/// smallest was already used. 0 (automatic) gives 512.
pub fn fallback_tile(tile: u32) -> Option<u32> {
    if tile == 0 {
        return Some(512);
    }
    [512, 256, 128, 64, 32].into_iter().find(|&t| t < tile)
}

/// The `-j` value for a folder, when the settings have none.
pub fn thread_count(images: usize, cpus: usize) -> String {
    let cores = cpus.max(1);
    if images < 4 {
        return "1:2:2".into();
    }
    let io = cores.div_ceil(2).clamp(1, 4);
    if images < 16 {
        let small = io.min(2);
        return format!("{small}:2:{small}");
    }
    format!("{io}:{}:{io}", cores.clamp(1, 8))
}

/// The arguments of upscayl-bin, which the Python backend takes too.
pub fn arguments(request: &External, tile: u32) -> Vec<String> {
    let text = |path: &Path| resolve_path(path).to_string_lossy().into_owned();
    let mut args = vec![
        "-i".into(),
        text(&request.input),
        "-o".into(),
        text(&request.output),
    ];
    let mut push = |flag: &str, value: String| {
        args.push(flag.to_string());
        args.push(value);
    };
    if let Size::Scale(scale) = request.size {
        if scale != name_scale(&request.model.id) {
            push("-s", scale.to_string());
        }
    }
    push("-m", text(&request.model.dir));
    push("-n", request.model.id.clone());
    if !request.gpu.is_empty() {
        push("-g", request.gpu.clone());
    }
    push("-f", request.format.extension().to_string());
    if let Size::Width(width) = request.size {
        push("-w", width.to_string());
    }
    push("-c", request.compression.to_string());
    if tile > 0 {
        // Smaller ones are refused by upscayl-bin.
        push("-t", tile.max(32).to_string());
    }
    if request.tta {
        args.push("-x".into());
    }
    if let Some(threads) = request.threads.as_ref().filter(|t| !t.is_empty()) {
        args.push("-j".into());
        args.push(threads.clone());
    }
    args
}

fn crashed(code: Option<i32>, tail: &str) -> Error {
    let code = code.map_or_else(|| "?".to_string(), |code| code.to_string());
    let detail = last_lines(tail);
    let space = if detail.is_empty() { "" } else { " " };
    Error::Failed(format!(
        "The upscaler exited unexpectedly (exit {code}).{space}{detail}"
    ))
}

fn last_lines(tail: &str) -> String {
    let lines: Vec<&str> = tail
        .split(['\n', '\r'])
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    lines[lines.len().saturating_sub(2)..].join(" | ")
}

fn command(tools: &Tools, request: &External) -> Result<Command> {
    if request.model.runtime == Runtime::Python {
        let entry = tools.native_entry();
        let python = tools.python.as_ref().filter(|_| entry.is_file());
        let Some(python) = python else {
            let message = format!("{BACKEND_MISSING_MESSAGE} (backend: {})", entry.display());
            return Err(crashed(Some(1), &message));
        };
        let mut command = process::command(python);
        let mut search = vec![tools.native_dir.clone()];
        if let Some(existing) = std::env::var_os("PYTHONPATH") {
            search.extend(std::env::split_paths(&existing));
        }
        command
            .arg(entry)
            .current_dir(&tools.native_dir)
            .env("PYTHONUNBUFFERED", "1")
            .env("PYTHONIOENCODING", "utf-8");
        if let Ok(search) = std::env::join_paths(search) {
            command.env("PYTHONPATH", search);
        }
        return Ok(command);
    }
    let bin = tools.upscayl_bin.as_ref().ok_or_else(|| {
        Error::failed("Error: upscayl-bin was not found, which this model needs.")
    })?;
    let mut command = process::command(bin);
    // Not the current folder, which may be the user's and hold other DLLs.
    if let Some(folder) = bin.parent() {
        command.current_dir(folder);
    }
    Ok(command)
}

fn stamp(file: &Path) -> Option<(SystemTime, u64)> {
    let meta = std::fs::metadata(file).ok().filter(|m| m.is_file())?;
    Some((meta.modified().ok()?, meta.len()))
}

/// The first "12.5%" of a line.
fn percent(line: &str) -> Option<f32> {
    let end = line.find('%')?;
    let number = |c: char| c.is_ascii_digit() || c == '.';
    let before = line[..end].trim_end_matches(number);
    line[before.len()..end].parse().ok()
}

enum Attempt {
    Done,
    OutOfMemory,
}

fn attempt(
    tools: &Tools,
    job: &JobContext,
    request: &External,
    tile: u32,
    events: &mut dyn FnMut(Event),
) -> Result<Attempt> {
    let mut command = command(tools, request)?;
    command.args(arguments(request, tile));
    let mut memory = false;
    let mut error = false;
    let mut recent = [String::new(), String::new()];
    let result = process::stream(command, Some(job), &mut |line| {
        events(Event::Text(line));
        if let Some(value) = percent(line) {
            events(Event::Percent(value));
        }
        if line.contains("Resizing") {
            events(Event::Resizing);
        }
        for _ in line.matches("Successful") {
            events(Event::Successful);
        }
        if !line.trim().is_empty() {
            recent.rotate_left(1);
            recent[1] = line.trim().to_string();
        }
        memory = is_memory_error(line);
        error = !memory && is_upscaler_error(line);
        // The program may carry on after an error and write nothing useful.
        !(memory || error)
    })?;
    if memory {
        return Ok(Attempt::OutOfMemory);
    }
    if error {
        return Err(Error::Failed(last_lines(&recent.join("\n"))));
    }
    if !result.status.success() {
        return Err(crashed(result.status.code(), &result.tail));
    }
    Ok(Attempt::Done)
}

/// Run the program for the model once, again with smaller tiles while the GPU
/// runs out of memory. Returns the tile size that worked, to keep it for later
/// pictures. For a single picture the output file must have been written.
pub fn run(
    tools: &Tools,
    job: &JobContext,
    request: &External,
    events: &mut dyn FnMut(Event),
) -> Result<u32> {
    let folder = request.input.is_dir();
    let before = stamp(&request.output);
    let mut tile = request.tile;
    let mut retries = 0;
    loop {
        job.check()?;
        match attempt(tools, job, request, tile, events)? {
            Attempt::Done => break,
            Attempt::OutOfMemory => {}
        }
        tile = match fallback_tile(tile) {
            Some(smaller) if retries < MEMORY_RETRIES => smaller,
            _ => return Err(Error::failed(OUT_OF_MEMORY_MESSAGE)),
        };
        retries += 1;
        events(Event::Retry { tile });
        // Give the driver a moment to release the failed allocation.
        std::thread::sleep(RETRY_DELAY);
    }
    let after = stamp(&request.output);
    if !folder && (after.is_none() || after == before) {
        return Err(Error::failed(NO_OUTPUT));
    }
    Ok(tile)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::{JobKind, Jobs};
    use crate::testing::{script, TempFolder};

    fn request(folder: &Path, id: &str) -> External {
        External {
            input: folder.join("in.png"),
            output: folder.join("out.png"),
            model: ModelSpec {
                id: id.into(),
                dir: folder.join("models"),
                runtime: Runtime::Ncnn,
            },
            format: ImageFormat::Png,
            size: Size::Native,
            compression: 0,
            tile: 0,
            tta: false,
            gpu: String::new(),
            threads: None,
        }
    }

    #[test]
    fn arguments_are_those_of_version_2() {
        let folder = TempFolder::new("arguments");
        let mut request = request(folder.path(), "upscayl-standard-4x");
        request.size = Size::Scale(4);
        let flags = |request: &External| {
            let args = arguments(request, request.tile);
            args.iter()
                .filter(|a| a.starts_with('-'))
                .cloned()
                .collect::<Vec<_>>()
        };
        assert_eq!(flags(&request), ["-i", "-o", "-m", "-n", "-f", "-c"]);
        request.size = Size::Scale(2);
        (request.gpu, request.tile, request.tta) = ("0,1".into(), 100, true);
        request.threads = Some("1:2:2".into());
        let all = [
            "-i", "-o", "-s", "-m", "-n", "-g", "-f", "-c", "-t", "-x", "-j",
        ];
        assert_eq!(flags(&request), all);
        request.size = Size::Width(800);
        let args = arguments(&request, 0);
        assert!(args.windows(2).any(|w| w == ["-w", "800"]));
        assert!(!args.contains(&"-s".to_string()) && !args.contains(&"-t".to_string()));
    }

    /// vulkan-memory.test.cjs and "upscaler errors" of version 2.
    #[test]
    fn errors_and_the_tile_ladder() {
        for text in [
            "vkAllocateMemory failed -2",
            "vk Allocated memory failed -2",
            "torch.OutOfMemoryError: CUDA out of memory.",
            "VK_ERROR_OUT_OF_DEVICE_MEMORY",
        ] {
            assert!(is_memory_error(text), "{text}");
        }
        assert!(!is_memory_error("decode image failed"));
        for text in [
            "Error: Invalid GPU Device",
            "RuntimeError: boom",
            "vkQueueSubmit failed -4",
            "decode image failed!",
        ] {
            assert!(is_upscaler_error(text), "{text}");
        }
        for text in [
            "input: C:/photos/Error.png",
            "C:/photos/failed.png -> out.png",
            "12.50%",
        ] {
            assert!(!is_upscaler_error(text), "{text}");
        }
        let ladder: Vec<_> = std::iter::successors(Some(0), |&t| fallback_tile(t)).collect();
        assert_eq!(ladder, [0, 512, 256, 128, 64, 32]);
        assert_eq!(fallback_tile(1000), Some(512));
        assert_eq!(fallback_tile(200), Some(128));
        assert_eq!(thread_count(1, 16), "1:2:2");
        assert_eq!(thread_count(10, 16), "2:2:2");
        assert_eq!(thread_count(100, 12), "4:8:4");
        assert_eq!(percent("done 12.50% of it"), Some(12.5));
        assert_eq!(percent("100 %"), None);
    }

    fn run_fake(folder: &Path, windows: &str, unix: &str) -> (Result<u32>, Vec<String>) {
        let tools = Tools {
            upscayl_bin: Some(script(folder, "fake", windows, unix)),
            ..Tools::default()
        };
        std::fs::write(folder.join("in.png"), "picture").unwrap();
        let job = Jobs::default().start(JobKind::Interactive);
        let mut seen = Vec::new();
        let result = run(&tools, &job, &request(folder, "m"), &mut |event| {
            if !matches!(event, Event::Text(_)) {
                seen.push(format!("{event:?}"));
            }
        });
        (result, seen)
    }

    #[test]
    fn progress_is_read_and_the_output_must_exist() {
        let folder = TempFolder::new("fake-run");
        let (result, seen) = run_fake(
            folder.path(),
            "echo 50.00%% 1>&2\r\ncopy /y \"%~2\" \"%~4\" >nul\r\necho Successful 1>&2",
            "echo '50.00%' >&2\ncp \"$2\" \"$4\"\necho Successful >&2",
        );
        assert_eq!(result, Ok(0));
        assert_eq!(seen, ["Percent(50.0)", "Successful"]);

        let empty = TempFolder::new("fake-empty");
        let (result, _) = run_fake(empty.path(), "exit /b 0", "exit 0");
        assert_eq!(result, Err(Error::failed(NO_OUTPUT)));
        let crash = TempFolder::new("fake-crash");
        let (result, _) = run_fake(
            crash.path(),
            "echo something odd 1>&2\r\nexit /b 3",
            "echo something odd >&2\nexit 3",
        );
        let text = result.unwrap_err().to_string();
        assert_eq!(
            text,
            "The upscaler exited unexpectedly (exit 3). something odd"
        );
    }

    #[test]
    fn running_out_of_memory_retries_with_smaller_tiles() {
        let folder = TempFolder::new("fake-memory");
        let (result, seen) = run_fake(
            folder.path(),
            "if exist \"%~dp0once\" goto ok\r\necho x>\"%~dp0once\"\r\n\
             echo vkAllocateMemory failed -2 1>&2\r\nexit /b 1\r\n:ok\r\n\
             copy /y \"%~2\" \"%~4\" >nul",
            "once=\"$(dirname \"$0\")/once\"\nif [ ! -e \"$once\" ]; then : > \"$once\"\n\
             echo 'vkAllocateMemory failed -2' >&2; exit 1; fi\ncp \"$2\" \"$4\"",
        );
        assert_eq!(result, Ok(512));
        assert_eq!(seen, ["Retry { tile: 512 }"]);
    }

    #[test]
    fn a_missing_backend_says_what_to_do() {
        let folder = TempFolder::new("no-python");
        let mut request = request(folder.path(), "x.pth");
        request.model.runtime = Runtime::Python;
        let job = Jobs::default().start(JobKind::Interactive);
        let result = run(&Tools::default(), &job, &request, &mut |_| {});
        let text = result.unwrap_err().to_string();
        assert!(text.starts_with("The upscaler exited unexpectedly (exit 1)."));
        assert!(text.contains("Set up AI backend"), "{text}");
    }
}
