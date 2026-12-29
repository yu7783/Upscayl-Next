//! The two ends of the frame pipeline: one decoder over the whole video, and one
//! encoder after the other over its segments. Neither makes the GPU wait at a
//! border: the next encoder is started early and the finished one ends on a
//! thread of its own.

use std::collections::{BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender};
use std::sync::{Arc, Mutex};

use upn_media::frames::{Decoder, Encoder, Killer};
use upn_media::pipeline::{Interrupt, Sink, Source};

use crate::jobs::{lock, JobContext};
use crate::process;

use super::args::Args;
use super::direct::{Director, Order, Tally};

/// Frames before the end of a segment at which the next encoder is started.
const EARLY: u64 = 30;

/// Every FFmpeg of a job, to end them all at once from any thread.
#[derive(Clone, Default)]
pub struct Kills(Arc<Mutex<(bool, Vec<Killer>)>>);

impl Kills {
    fn add(&self, killer: Killer) {
        let mut list = lock(&self.0);
        if list.0 {
            killer.kill();
        }
        list.1.push(killer);
    }

    pub fn all(&self) {
        let mut list = lock(&self.0);
        list.0 = true;
        list.1.iter().for_each(Killer::kill);
    }

    fn killed(&self) -> bool {
        lock(&self.0).0
    }
}

pub fn encoder(ffmpeg: &Path, args: &Args, kills: &Kills) -> upn_media::Result<Encoder> {
    let encoder = Encoder::spawn(ffmpeg, &args.0)?;
    process::adopt(encoder.pid());
    kills.add(encoder.killer());
    Ok(encoder)
}

fn decoder(ffmpeg: &Path, args: &Args, kills: &Kills) -> upn_media::Result<Decoder> {
    let decoder = Decoder::spawn(ffmpeg, &args.0)?;
    process::adopt(decoder.pid());
    kills.add(decoder.killer());
    Ok(decoder)
}

/// What the source tells the thread that reports progress.
#[derive(Default)]
pub struct Decoded {
    /// Frames of the video read so far, also those of finished segments.
    pub frames: AtomicU64,
    /// The hardware decoder was given up.
    pub software: AtomicBool,
    /// What the frames were made of.
    pub tally: Arc<Mutex<Tally>>,
}

/// What to do with the frames that the source has handed out, in their order.
pub type Orders = Arc<Mutex<VecDeque<Order>>>;

/// The frames of the segments that are still to do, from one decoder.
pub struct FrameSource {
    ffmpeg: PathBuf,
    software: Args,
    decoder: Decoder,
    hardware: bool,
    director: Director,
    orders: Orders,
    seen: Arc<Decoded>,
    kills: Kills,
}

pub struct SourceRequest {
    pub ffmpeg: PathBuf,
    pub hardware: Option<Args>,
    pub software: Args,
    pub director: Director,
}

impl FrameSource {
    pub fn new(
        request: SourceRequest,
        seen: Arc<Decoded>,
        kills: &Kills,
    ) -> upn_media::Result<FrameSource> {
        let hardware = request.hardware.is_some();
        let first = request.hardware.as_ref().unwrap_or(&request.software);
        seen.software.store(!hardware, Ordering::SeqCst);
        Ok(FrameSource {
            decoder: decoder(&request.ffmpeg, first, kills)?,
            ffmpeg: request.ffmpeg,
            software: request.software,
            hardware,
            director: request.director,
            orders: Orders::default(),
            seen,
            kills: kills.clone(),
        })
    }

    /// Start again without hardware decoding and drop what was already read.
    fn restart(&mut self, frame: &mut [u8]) -> upn_media::Result<()> {
        self.hardware = false;
        self.seen.software.store(true, Ordering::SeqCst);
        self.decoder = decoder(&self.ffmpeg, &self.software, &self.kills)?;
        for _ in 0..self.seen.frames.load(Ordering::SeqCst) {
            if !self.decoder.read_frame(frame)? {
                return Err(std::io::Error::other(
                    "The software decoder yields fewer frames than the hardware decoder did.",
                )
                .into());
            }
        }
        Ok(())
    }

    /// The next frame as decoded.
    fn decoded(&mut self, frame: &mut [u8]) -> upn_media::Result<bool> {
        loop {
            let read = self.seen.frames.load(Ordering::SeqCst);
            match self.decoder.read_frame(frame) {
                Ok(true) => {
                    self.seen.frames.store(read + 1, Ordering::SeqCst);
                    return Ok(true);
                }
                Ok(false) if self.hardware && read == 0 => self.restart(frame)?,
                Ok(false) => return Ok(false),
                Err(_) if self.hardware && !self.kills.killed() => self.restart(frame)?,
                Err(error) => return Err(error),
            }
        }
    }

    /// The next frame of a segment that is still to do. What to do with it is
    /// added to `orders`.
    pub fn next_frame(&mut self, frame: &mut [u8]) -> upn_media::Result<bool> {
        // Taken out so that it can read from the rest of the source.
        let mut director = std::mem::replace(&mut self.director, Director::idle());
        let result = loop {
            match director.next(frame, &mut |buffer| self.decoded(buffer)) {
                Ok(Some((index, order))) => {
                    if !director.finished(index) {
                        lock(&self.orders).push_back(order);
                        break Ok(true);
                    }
                }
                Ok(None) => break Ok(false),
                Err(error) => break Err(error),
            }
        };
        self.director = director;
        result
    }

    pub fn orders(&self) -> Orders {
        self.orders.clone()
    }
}

impl Source for FrameSource {
    fn read(&mut self, frame: &mut [u8]) -> upn_media::Result<bool> {
        self.next_frame(frame)
    }

    fn interrupt(&self) -> Interrupt {
        let kills = self.kills.clone();
        Box::new(move || kills.all())
    }
}

/// A finished encoder on its way to the thread that waits for it.
pub struct Closing {
    encoder: Encoder,
    index: u64,
    frames: u64,
}

pub type Failure = Arc<Mutex<Option<upn_media::Error>>>;

/// Wait for each encoder and accept its segment. Only a segment whose frames
/// were all sent arrives here; it counts when FFmpeg ended successfully and the
/// job was not stopped, because a killed FFmpeg leaves a shortened file.
pub fn close_segments(
    closing: Receiver<Closing>,
    job: &JobContext,
    failure: &Failure,
    accept: &mut dyn FnMut(u64, u64) -> std::io::Result<()>,
) {
    for next in closing {
        let result = next.encoder.close().and_then(|()| {
            if job.stopped() {
                return Ok(());
            }
            Ok(accept(next.index, next.frames)?)
        });
        if let Err(error) = result {
            lock(failure).get_or_insert(error);
        }
    }
}

struct Open {
    encoder: Encoder,
    index: u64,
    frames: u64,
}

/// The encoders of the segments, one after the other.
pub struct SegmentSink<A> {
    ffmpeg: PathBuf,
    /// The arguments for the encoder of a segment.
    args: A,
    per: u64,
    done: BTreeSet<u64>,
    /// The number of the last segment that was opened.
    last: u64,
    current: Option<Open>,
    early: Option<Open>,
    closing: SyncSender<Closing>,
    /// Disconnects when the closing thread has ended.
    closed: Receiver<()>,
    failure: Failure,
    kills: Kills,
}

impl<A: Fn(u64) -> Args + Send> SegmentSink<A> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        ffmpeg: PathBuf,
        args: A,
        per: u64,
        done: BTreeSet<u64>,
        closing: SyncSender<Closing>,
        closed: Receiver<()>,
        failure: Failure,
        kills: Kills,
    ) -> SegmentSink<A> {
        SegmentSink {
            ffmpeg,
            args,
            per,
            done,
            last: 0,
            current: None,
            early: None,
            closing,
            closed,
            failure,
            kills,
        }
    }

    fn after(&self, index: u64) -> u64 {
        let mut next = index + 1;
        while self.done.contains(&next) {
            next += 1;
        }
        next
    }

    fn open(&self, index: u64) -> upn_media::Result<Open> {
        Ok(Open {
            encoder: encoder(&self.ffmpeg, &(self.args)(index), &self.kills)?,
            index,
            frames: 0,
        })
    }

    fn failed(&self) -> upn_media::Result<()> {
        lock(&self.failure).take().map_or(Ok(()), Err)
    }

    /// Waits while the segment before is still closing.
    fn hand_over(&mut self, open: Open) -> upn_media::Result<()> {
        let closing = Closing {
            encoder: open.encoder,
            index: open.index,
            frames: open.frames,
        };
        self.closing
            .send(closing)
            .map_err(|_| std::io::Error::other("The encoder thread ended.").into())
    }
}

impl<A: Fn(u64) -> Args + Send> Sink for SegmentSink<A> {
    fn write(&mut self, frame: &[u8]) -> upn_media::Result<()> {
        self.failed()?;
        let mut open = match self.current.take() {
            Some(open) => open,
            None => {
                let index = self.after(self.last);
                self.last = index;
                match self.early.take() {
                    Some(early) => early,
                    None => self.open(index)?,
                }
            }
        };
        open.encoder.write_frame(frame)?;
        open.frames += 1;
        if self.per != u64::MAX && open.frames == self.per.saturating_sub(EARLY) {
            self.early = Some(self.open(self.after(open.index))?);
        }
        if open.frames == self.per {
            self.hand_over(open)
        } else {
            self.current = Some(open);
            Ok(())
        }
    }

    fn finish(mut self) -> upn_media::Result<()> {
        if let Some(open) = self.current.take() {
            self.hand_over(open)?;
        }
        // Its unfinished file is removed by the caller.
        self.early = None;
        let SegmentSink {
            closing,
            closed,
            failure,
            ..
        } = self;
        drop(closing);
        while closed.recv().is_ok() {}
        let failed = lock(&failure).take();
        failed.map_or(Ok(()), Err)
    }

    fn interrupt(&self) -> Interrupt {
        let kills = self.kills.clone();
        Box::new(move || kills.all())
    }
}

#[cfg(test)]
mod tests {
    use super::super::direct::{Differential, Setup};
    use super::*;

    /// `count` grey pictures, the n-th of level `n * 40`, as raw RGBA.
    fn pictures(size: &str, count: u32) -> Args {
        let mut args = Args::default();
        let source = format!("nullsrc=s={size}:r=1,geq=r=N*40:g=N*40:b=N*40,format=rgba");
        args.add(["-v", "error", "-f", "lavfi", "-i", &source]);
        args.add(["-frames:v", &count.to_string(), "-f", "rawvideo", "pipe:1"]);
        args
    }

    #[test]
    fn a_failing_hardware_decoder_is_replaced_in_the_middle() {
        let Some(ffmpeg) = process::find_executable("ffmpeg") else {
            return;
        };
        // 24 bytes: one and a half frames, so it fails after the first one.
        let broken = pictures("6x1", 1);
        let seen = Arc::new(Decoded::default());
        let setup = Setup {
            size: (2, 2),
            per: 2,
            done: BTreeSet::from([2]),
            differential: Differential::Off,
            reach: 0,
            members: None,
            anime: 0,
            restore: false,
        };
        let request = SourceRequest {
            ffmpeg,
            hardware: Some(broken),
            software: pictures("2x2", 6),
            director: Director::new(setup, seen.tally.clone()),
        };
        let mut source = FrameSource::new(request, seen.clone(), &Kills::default()).unwrap();
        let mut frame = [0; 16];
        let mut got = Vec::new();
        while source.next_frame(&mut frame).unwrap() {
            got.push(frame[0]);
        }
        // The first came from the broken decoder, frames 2 and 3 belong to a
        // finished segment.
        assert_eq!(got.len(), 4, "{got:?}");
        assert!(got[1] > 0 && got[2] > got[1] + 80, "{got:?}");
        assert!(seen.software.load(Ordering::SeqCst));
        assert_eq!(seen.frames.load(Ordering::SeqCst), 6);
    }
}
