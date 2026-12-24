//! The pipeline with fake stages: no FFmpeg and no GPU.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use upn_media::pipeline::{run, Config, Interrupt, Sink, Source, Stats};
use upn_media::{Error, Result};

const SIZE: usize = 16;

fn failure(what: &str) -> Error {
    Error::Io(std::io::Error::other(what.to_string()))
}

/// Blocks until the flag is set, like a pipe until its process is killed.
fn hang(flag: &AtomicBool) -> Error {
    let start = Instant::now();
    while !flag.load(Ordering::SeqCst) {
        assert!(start.elapsed() < Duration::from_secs(10), "not interrupted");
        std::thread::sleep(Duration::from_millis(1));
    }
    failure("broken pipe")
}

#[derive(Default)]
struct Numbers {
    frames: u32,
    next: u32,
    fail_at: Option<u32>,
    hang_at: Option<u32>,
    interrupted: Arc<AtomicBool>,
}

impl Source for Numbers {
    fn read(&mut self, frame: &mut [u8]) -> Result<bool> {
        if self.fail_at == Some(self.next) {
            return Err(failure("source failed"));
        }
        if self.hang_at == Some(self.next) {
            return Err(hang(&self.interrupted));
        }
        if self.next == self.frames {
            return Ok(false);
        }
        frame.fill(0);
        frame[..4].copy_from_slice(&self.next.to_le_bytes());
        self.next += 1;
        Ok(true)
    }

    fn interrupt(&self) -> Interrupt {
        let flag = self.interrupted.clone();
        Box::new(move || flag.store(true, Ordering::SeqCst))
    }
}

#[derive(Default, Clone)]
struct Collected {
    values: Arc<Mutex<Vec<u32>>>,
    finished: Arc<AtomicBool>,
    interrupted: Arc<AtomicBool>,
}

#[derive(Default)]
struct Collect {
    into: Collected,
    fail_at: Option<usize>,
    hang_at: Option<usize>,
    fail_finish: bool,
    delay: Duration,
}

impl Sink for Collect {
    fn write(&mut self, frame: &[u8]) -> Result<()> {
        let count = self.into.values.lock().unwrap().len();
        if self.fail_at == Some(count) {
            return Err(failure("sink failed"));
        }
        if self.hang_at == Some(count) {
            return Err(hang(&self.into.interrupted));
        }
        std::thread::sleep(self.delay);
        let value = u32::from_le_bytes(frame[..4].try_into().unwrap());
        self.into.values.lock().unwrap().push(value);
        Ok(())
    }

    fn finish(self) -> Result<()> {
        if self.fail_finish {
            return Err(failure("finish failed"));
        }
        self.into.finished.store(true, Ordering::SeqCst);
        Ok(())
    }

    fn interrupt(&self) -> Interrupt {
        let flag = self.into.interrupted.clone();
        Box::new(move || flag.store(true, Ordering::SeqCst))
    }
}

fn source(frames: u32) -> Numbers {
    Numbers {
        frames,
        ..Numbers::default()
    }
}

fn double(_: u64, input: &[u8], output: &mut [u8]) -> Result<()> {
    let value = u32::from_le_bytes(input[..4].try_into().unwrap());
    output[..4].copy_from_slice(&(value * 2).to_le_bytes());
    Ok(())
}

fn go(source: Numbers, sink: Collect) -> Result<Stats> {
    run(source, sink, Config::new(SIZE, SIZE), double, |_| true)
}

fn message(result: Result<Stats>) -> String {
    result.expect_err("an error").to_string()
}

#[test]
fn frames_arrive_in_order_in_reused_buffers() {
    let sink = Collect {
        delay: Duration::from_micros(100),
        ..Collect::default()
    };
    let seen = sink.into.clone();
    let mut buffers = std::collections::HashSet::new();
    let mut last = 0;
    let stats = run(
        source(200),
        sink,
        Config::new(SIZE, SIZE),
        |index, input, output| {
            assert_eq!(input.len(), SIZE);
            assert_eq!(input[..4], (index as u32).to_le_bytes());
            buffers.insert(input.as_ptr() as usize);
            buffers.insert(output.as_ptr() as usize);
            double(index, input, output)
        },
        |done| {
            assert!(done >= last && done <= 200);
            last = done;
            true
        },
    )
    .unwrap();
    assert_eq!((stats.frames, last), (200, 200));
    assert_eq!(
        *seen.values.lock().unwrap(),
        (0..200).map(|i| i * 2).collect::<Vec<_>>()
    );
    assert!(seen.finished.load(Ordering::SeqCst));
    assert!(buffers.len() <= 6, "{}", buffers.len());
}

#[test]
fn the_source_may_end_early() {
    // The caller expected more; the count tells.
    for frames in [0, 1, 5] {
        let sink = Collect::default();
        let seen = sink.into.clone();
        let stats = go(source(frames), sink).unwrap();
        assert_eq!(stats.frames, u64::from(frames));
        assert!(seen.finished.load(Ordering::SeqCst));
    }
}

#[test]
fn a_source_error_stops_everything() {
    let numbers = Numbers {
        fail_at: Some(3),
        ..source(100)
    };
    let sink = Collect::default();
    let seen = sink.into.clone();
    assert_eq!(message(go(numbers, sink)), "source failed");
    assert!(!seen.finished.load(Ordering::SeqCst));
    assert!(seen.interrupted.load(Ordering::SeqCst));
}

#[test]
fn a_failing_frame_function_stops_a_blocked_source() {
    let numbers = Numbers {
        hang_at: Some(2),
        ..source(100)
    };
    let result = run(
        numbers,
        Collect::default(),
        Config::new(SIZE, SIZE),
        |index, _, _| match index {
            1 => Err(failure("GPU failed")),
            _ => Ok(()),
        },
        |_| true,
    );
    assert_eq!(message(result), "GPU failed");
}

#[test]
fn a_sink_error_stops_a_blocked_source() {
    let numbers = Numbers {
        hang_at: Some(3),
        ..source(100)
    };
    let sink = Collect {
        fail_at: Some(1),
        ..Collect::default()
    };
    assert_eq!(message(go(numbers, sink)), "sink failed");
    let sink = Collect {
        fail_finish: true,
        ..Collect::default()
    };
    assert_eq!(message(go(source(3), sink)), "finish failed");
}

#[test]
fn cancelling_works_in_every_state() {
    // While frames flow, and while the source or the sink blocks.
    for (hang_source, hang_sink) in [(None, None), (Some(2), None), (None, Some(2))] {
        let numbers = Numbers {
            hang_at: hang_source,
            ..source(u32::MAX)
        };
        let sink = Collect {
            hang_at: hang_sink,
            delay: Duration::from_millis(1),
            ..Collect::default()
        };
        let seen = sink.into.clone();
        let start = Instant::now();
        let result = run(numbers, sink, Config::new(SIZE, SIZE), double, |_| {
            start.elapsed() < Duration::from_millis(300)
        });
        assert!(matches!(result, Err(Error::Stopped)), "{result:?}");
        assert!(!seen.finished.load(Ordering::SeqCst));
    }
}

#[test]
#[should_panic]
fn a_panic_gets_out_although_the_source_blocks() {
    let numbers = Numbers {
        hang_at: Some(2),
        ..source(100)
    };
    let _ = run(
        numbers,
        Collect::default(),
        Config::new(SIZE, SIZE),
        |_, _, _| panic!("bug"),
        |_| true,
    );
}
