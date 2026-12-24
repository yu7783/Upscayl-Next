//! Source -> frame function -> sink. The source and the sink have their own
//! threads; the frame function runs on the calling thread, because the types of
//! the engine stay on the thread that made them. A fixed set of buffers goes
//! round, which bounds the queues and allocates nothing per frame.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::{Error, Result};

/// How often `progress` is asked while nothing finishes.
const POLL: Duration = Duration::from_millis(100);

/// Unblocks a source or a sink from another thread. It may be called while or
/// after the stage runs.
pub type Interrupt = Box<dyn Fn() + Send + Sync>;

pub trait Source: Send {
    /// Fill `frame` with the next frame; `false` after the last one.
    fn read(&mut self, frame: &mut [u8]) -> Result<bool>;

    /// How to make a blocked `read` return. A source that can block for long
    /// must provide this, or the pipeline cannot be cancelled.
    fn interrupt(&self) -> Interrupt {
        Box::new(|| {})
    }
}

pub trait Sink: Send {
    fn write(&mut self, frame: &[u8]) -> Result<()>;

    /// Only called after all frames were written successfully.
    fn finish(self) -> Result<()>
    where
        Self: Sized,
    {
        Ok(())
    }

    /// As `Source::interrupt`, for `write` and `finish`.
    fn interrupt(&self) -> Interrupt {
        Box::new(|| {})
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Config {
    pub input_bytes: usize,
    pub output_bytes: usize,
    /// Buffers on each side of the frame function, at least 2 so that the
    /// stages overlap.
    pub buffers: usize,
}

impl Config {
    pub fn new(input_bytes: usize, output_bytes: usize) -> Config {
        Config {
            input_bytes,
            output_bytes,
            buffers: 3,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Stats {
    /// Frames that reached the sink. The caller compares this with what it
    /// expected: a source may end early without an error.
    pub frames: u64,
    pub total: Duration,
    /// Time spent in the frame function.
    pub process: Duration,
    /// Time the frame function waited for the next input.
    pub wait_for_source: Duration,
    /// Time the frame function waited for the sink to free a buffer.
    pub wait_for_sink: Duration,
    /// From the last processed frame until the sink had finished.
    pub drain: Duration,
}

/// The first error, which stops all stages.
struct Abort {
    cause: Mutex<Option<Error>>,
    stopped: AtomicBool,
    interrupts: [Interrupt; 2],
}

impl Abort {
    fn fail(&self, error: Error) {
        {
            let mut cause = self.cause.lock().unwrap_or_else(PoisonError::into_inner);
            if cause.is_some() {
                // Follows from the first one.
                return;
            }
            *cause = Some(error);
            self.stopped.store(true, Ordering::SeqCst);
        }
        self.interrupts.iter().for_each(|interrupt| interrupt());
    }

    fn stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }
}

/// Stops the other stages when a stage panics, so that the panic gets out.
struct OnPanic<'a>(&'a Abort);

impl Drop for OnPanic<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0.fail(Error::Stopped);
        }
    }
}

/// Run all frames of `source` through `process` into `sink`.
///
/// `process` gets the number of the frame, the input and an output buffer that
/// it has to fill completely: it still holds an older frame. `progress` gets the
/// number of written frames, after every processed frame and regularly while
/// waiting, and returns whether to go on; the result is then `Error::Stopped`.
/// A single call of `process` is not interrupted.
pub fn run<S: Source, K: Sink>(
    mut source: S,
    mut sink: K,
    config: Config,
    mut process: impl FnMut(u64, &[u8], &mut [u8]) -> Result<()>,
    mut progress: impl FnMut(u64) -> bool,
) -> Result<Stats> {
    let start = Instant::now();
    let count = config.buffers.max(1);
    let abort = Abort {
        cause: Mutex::new(None),
        stopped: AtomicBool::new(false),
        interrupts: [source.interrupt(), sink.interrupt()],
    };
    let written = AtomicU64::new(0);
    let mut stats = Stats::default();

    // No send ever blocks: each channel has room for all buffers that exist.
    let (free_input, empty_input) = sync_channel::<Vec<u8>>(count);
    let (read_input, full_input) = sync_channel::<Vec<u8>>(count);
    let (free_output, empty_output) = sync_channel::<Vec<u8>>(count);
    let (made_output, full_output) = sync_channel::<Vec<u8>>(count);
    let (sink_done, done) = sync_channel::<()>(0);
    for _ in 0..count {
        let _ = free_input.send(vec![0; config.input_bytes]);
        let _ = free_output.send(vec![0; config.output_bytes]);
    }

    std::thread::scope(|scope| {
        let (abort, written) = (&abort, &written);
        let _guard = OnPanic(abort);

        scope.spawn(move || {
            let _guard = OnPanic(abort);
            for mut frame in empty_input {
                if abort.stopped() {
                    break;
                }
                match source.read(&mut frame) {
                    Ok(true) => {
                        if read_input.send(frame).is_err() {
                            break;
                        }
                    }
                    Ok(false) => break,
                    Err(error) => {
                        // Before the channel closes, which looks like the end.
                        abort.fail(error);
                        break;
                    }
                }
            }
        });

        scope.spawn(move || {
            let _guard = OnPanic(abort);
            // Disconnects `done` when this thread ends.
            let _done = sink_done;
            for frame in full_output {
                if abort.stopped() {
                    break;
                }
                if let Err(error) = sink.write(&frame) {
                    abort.fail(error);
                    break;
                }
                written.fetch_add(1, Ordering::SeqCst);
                // Nobody takes it after the last frame.
                let _ = free_output.send(frame);
            }
            if !abort.stopped() {
                if let Err(error) = sink.finish() {
                    abort.fail(error);
                }
            }
        });

        let mut go_on = || {
            if !abort.stopped() && !progress(written.load(Ordering::SeqCst)) {
                abort.fail(Error::Stopped);
            }
        };
        // `None` at the end of the channel or after a failure.
        let next = |from: &Receiver<Vec<u8>>, waited: &mut Duration, go_on: &mut dyn FnMut()| {
            let start = Instant::now();
            let frame = loop {
                if abort.stopped() {
                    break None;
                }
                match from.recv_timeout(POLL) {
                    Ok(frame) => break Some(frame),
                    Err(RecvTimeoutError::Disconnected) => break None,
                    Err(RecvTimeoutError::Timeout) => go_on(),
                }
            };
            *waited += start.elapsed();
            frame
        };

        let mut index = 0;
        while let Some(input) = next(&full_input, &mut stats.wait_for_source, &mut go_on) {
            let Some(mut output) = next(&empty_output, &mut stats.wait_for_sink, &mut go_on) else {
                break;
            };
            let begin = Instant::now();
            let result = process(index, &input, &mut output);
            stats.process += begin.elapsed();
            if let Err(error) = result {
                abort.fail(error);
                break;
            }
            index += 1;
            let _ = free_input.send(input);
            let _ = made_output.send(output);
            go_on();
        }
        // Ends the source after a failure and tells the sink that this is all.
        drop(free_input);
        drop(made_output);
        let begin = Instant::now();
        while done.recv_timeout(POLL) == Err(RecvTimeoutError::Timeout) {
            go_on();
        }
        stats.drain = begin.elapsed();
    });

    if let Some(error) = abort
        .cause
        .into_inner()
        .unwrap_or_else(PoisonError::into_inner)
    {
        return Err(error);
    }
    stats.frames = written.into_inner();
    stats.total = start.elapsed();
    progress(stats.frames);
    Ok(stats)
}
