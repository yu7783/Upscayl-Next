//! FFmpeg as a child process with raw frames on a pipe. The caller gives the
//! program and all arguments; they have to match the frame size: the decoder
//! writes `-f rawvideo -pix_fmt <format> pipe:1`, the encoder reads the same
//! from `pipe:0`. Rows and frames are tightly packed.

use std::collections::VecDeque;
use std::ffi::OsStr;
use std::io::{ErrorKind, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::error::Role;
use crate::pipeline::{Interrupt, Sink, Source};
use crate::{Error, Result};

/// Lines of stderr that are kept for errors.
const LOG_LINES: usize = 50;
/// Longer lines are cut.
const LOG_LINE_BYTES: usize = 1000;
/// Time for an encoder that closed its input to end by itself.
const EXIT_TIME: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelFormat {
    Rgba8,
    /// 16 bits per channel, little endian. The engine takes only 8 bits so far.
    Rgba16,
}

impl PixelFormat {
    /// The name for `-pix_fmt`.
    pub fn ffmpeg_name(self) -> &'static str {
        match self {
            PixelFormat::Rgba8 => "rgba",
            PixelFormat::Rgba16 => "rgba64le",
        }
    }

    pub fn bytes_per_pixel(self) -> usize {
        match self {
            PixelFormat::Rgba8 => 4,
            PixelFormat::Rgba16 => 8,
        }
    }

    /// Bytes of one tightly packed frame.
    pub fn frame_bytes(self, width: u32, height: u32) -> usize {
        width as usize * height as usize * self.bytes_per_pixel()
    }
}

fn lock(child: &Mutex<Child>) -> MutexGuard<'_, Child> {
    child.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Ends a process from any thread, which also unblocks its pipes.
#[derive(Clone)]
pub struct Killer(Arc<Mutex<Child>>);

impl Killer {
    fn pid(&self) -> u32 {
        lock(&self.0).id()
    }

    pub fn kill(&self) {
        // Fails only if the process has already ended.
        let _ = lock(&self.0).kill();
    }
}

struct Process {
    child: Arc<Mutex<Child>>,
    log: Option<JoinHandle<String>>,
    role: Role,
}

impl Process {
    fn spawn<A: AsRef<OsStr>>(
        role: Role,
        program: &Path,
        args: &[A],
    ) -> Result<(Process, Option<ChildStdin>, Option<ChildStdout>)> {
        let mut command = Command::new(program);
        command.args(args).stderr(Stdio::piped());
        match role {
            Role::Decoder => command.stdin(Stdio::null()).stdout(Stdio::piped()),
            Role::Encoder => command.stdin(Stdio::piped()).stdout(Stdio::null()),
        };
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command.spawn().map_err(|error| Error::Start {
            program: program.to_path_buf(),
            error,
        })?;
        let (stdin, stdout) = (child.stdin.take(), child.stdout.take());
        let stderr = child.stderr.take();
        let mut process = Process {
            child: Arc::new(Mutex::new(child)),
            log: None,
            role,
        };
        // Read all the time: a full pipe would stop FFmpeg.
        if let Some(stderr) = stderr {
            let reader = std::thread::Builder::new().name("ffmpeg stderr".into());
            process.log = Some(reader.spawn(move || tail(stderr))?);
        }
        Ok((process, stdin, stdout))
    }

    fn killer(&self) -> Killer {
        Killer(self.child.clone())
    }

    /// Wait for the end without holding the lock, so that `Killer` still works.
    /// After `limit` the process is killed.
    fn wait(&self, limit: Option<Duration>) -> Result<ExitStatus> {
        let start = Instant::now();
        let mut pause = Duration::from_micros(200);
        loop {
            {
                let mut child = lock(&self.child);
                if let Some(status) = child.try_wait()? {
                    return Ok(status);
                }
                if limit.is_some_and(|limit| start.elapsed() >= limit) {
                    child.kill()?;
                    return Ok(child.wait()?);
                }
            }
            std::thread::sleep(pause);
            pause = (pause * 2).min(Duration::from_millis(10));
        }
    }

    /// The error for a process that has ended.
    fn failure(&mut self, status: ExitStatus) -> Error {
        let log = self.log.take().and_then(|thread| thread.join().ok());
        Error::Ffmpeg {
            role: self.role,
            status,
            log: log.unwrap_or_default(),
        }
    }
}

impl Drop for Process {
    /// No process is left behind, running or as a zombie.
    fn drop(&mut self) {
        {
            let mut child = lock(&self.child);
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(thread) = self.log.take() {
            let _ = thread.join();
        }
    }
}

/// The last lines of a stream. FFmpeg ends progress lines with `\r`.
fn tail(mut stream: impl Read) -> String {
    let mut lines: VecDeque<String> = VecDeque::new();
    let mut line = Vec::new();
    let mut chunk = [0; 4096];
    let mut finish = |line: &mut Vec<u8>| {
        if !line.is_empty() {
            if lines.len() == LOG_LINES {
                lines.pop_front();
            }
            lines.push_back(String::from_utf8_lossy(line).into_owned());
            line.clear();
        }
    };
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(count) => {
                for &byte in &chunk[..count] {
                    if byte == b'\n' || byte == b'\r' {
                        finish(&mut line);
                    } else if line.len() < LOG_LINE_BYTES {
                        line.push(byte);
                    }
                }
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    finish(&mut line);
    Vec::from(lines).join("\n")
}

/// Read until `buffer` is full or the stream ends; returns the bytes read.
fn fill(stream: &mut impl Read, buffer: &mut [u8]) -> std::io::Result<usize> {
    let mut filled = 0;
    while filled < buffer.len() {
        match stream.read(&mut buffer[filled..]) {
            Ok(0) => break,
            Ok(count) => filled += count,
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(filled)
}

/// An FFmpeg that writes raw frames to its standard output.
pub struct Decoder {
    // Dropped first, which kills FFmpeg before its pipe closes.
    process: Process,
    stdout: ChildStdout,
}

impl Decoder {
    pub fn spawn<A: AsRef<OsStr>>(program: &Path, args: &[A]) -> Result<Decoder> {
        let (process, _, stdout) = Process::spawn(Role::Decoder, program, args)?;
        let stdout = stdout.expect("the pipe was asked for");
        Ok(Decoder { process, stdout })
    }

    pub fn killer(&self) -> Killer {
        self.process.killer()
    }

    /// The process id, for the job object of the app.
    pub fn pid(&self) -> u32 {
        self.process.killer().pid()
    }

    /// Fill `frame` with the next frame. `false` after the last one, if FFmpeg
    /// ended successfully.
    pub fn read_frame(&mut self, frame: &mut [u8]) -> Result<bool> {
        let got = fill(&mut self.stdout, frame)?;
        if got == frame.len() && got > 0 {
            return Ok(true);
        }
        let status = self.process.wait(None)?;
        if !status.success() {
            Err(self.process.failure(status))
        } else if got > 0 {
            Err(Error::PartialFrame {
                got,
                size: frame.len(),
            })
        } else {
            Ok(false)
        }
    }
}

impl Source for Decoder {
    fn read(&mut self, frame: &mut [u8]) -> Result<bool> {
        self.read_frame(frame)
    }

    fn interrupt(&self) -> Interrupt {
        let killer = self.killer();
        Box::new(move || killer.kill())
    }
}

/// An FFmpeg that reads raw frames from its standard input.
pub struct Encoder {
    process: Process,
    stdin: Option<ChildStdin>,
}

impl Encoder {
    pub fn spawn<A: AsRef<OsStr>>(program: &Path, args: &[A]) -> Result<Encoder> {
        let (process, stdin, _) = Process::spawn(Role::Encoder, program, args)?;
        Ok(Encoder { process, stdin })
    }

    pub fn killer(&self) -> Killer {
        self.process.killer()
    }

    /// The process id, for the job object of the app.
    pub fn pid(&self) -> u32 {
        self.process.killer().pid()
    }

    /// A broken pipe is reported with what FFmpeg said about it.
    pub fn write_frame(&mut self, frame: &[u8]) -> Result<()> {
        let written = match &mut self.stdin {
            Some(stdin) => stdin.write_all(frame),
            None => Err(ErrorKind::BrokenPipe.into()),
        };
        if written.is_ok() {
            return Ok(());
        }
        self.stdin = None;
        let status = self.process.wait(Some(EXIT_TIME))?;
        Err(self.process.failure(status))
    }

    /// Close the input and wait until the file is written.
    pub fn close(mut self) -> Result<()> {
        self.stdin = None;
        let status = self.process.wait(None)?;
        if status.success() {
            Ok(())
        } else {
            Err(self.process.failure(status))
        }
    }
}

impl Sink for Encoder {
    fn write(&mut self, frame: &[u8]) -> Result<()> {
        self.write_frame(frame)
    }

    fn finish(self) -> Result<()> {
        self.close()
    }

    fn interrupt(&self) -> Interrupt {
        let killer = self.killer();
        Box::new(move || killer.kill())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns a few bytes at a time.
    struct Trickle<'a>(&'a [u8], usize);

    impl Read for Trickle<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            self.1 += 1;
            if self.1.is_multiple_of(3) {
                return Err(ErrorKind::Interrupted.into());
            }
            let count = buffer.len().min(self.0.len()).min(self.1 % 5 + 1);
            let (now, later) = self.0.split_at(count);
            buffer[..count].copy_from_slice(now);
            self.0 = later;
            Ok(count)
        }
    }

    #[test]
    fn short_reads_are_joined() {
        let data: Vec<u8> = (0..50).collect();
        let mut stream = Trickle(&data, 0);
        let mut frame = [0; 20];
        for expected in [&data[..20], &data[20..40]] {
            assert_eq!(fill(&mut stream, &mut frame).unwrap(), 20);
            assert_eq!(frame, expected);
        }
        assert_eq!(fill(&mut stream, &mut frame).unwrap(), 10);
        assert_eq!(fill(&mut stream, &mut frame).unwrap(), 0);
    }

    #[test]
    fn the_log_keeps_the_last_lines() {
        let mut text: String = (0..200).map(|i| format!("line {i}\r\n")).collect();
        text.push_str(&"x".repeat(5000));
        let log = tail(text.as_bytes());
        let lines: Vec<&str> = log.lines().collect();
        assert_eq!(lines.len(), LOG_LINES);
        assert_eq!(lines[0], "line 151");
        assert_eq!(lines[LOG_LINES - 1].len(), LOG_LINE_BYTES);
    }

    #[test]
    fn frame_sizes() {
        assert_eq!(PixelFormat::Rgba8.frame_bytes(1280, 720), 3_686_400);
        assert_eq!(PixelFormat::Rgba16.frame_bytes(3, 2), 48);
    }

    #[test]
    fn a_missing_program_is_named() {
        let error = Decoder::spawn(Path::new("no-such-ffmpeg"), &["-version"])
            .err()
            .unwrap();
        assert!(matches!(error, Error::Start { .. }), "{error}");
        assert!(error.to_string().contains("no-such-ffmpeg"));
    }
}
