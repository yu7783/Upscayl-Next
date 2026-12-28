//! The progress of a video job as the page shows it.

use crate::types::VideoProgressInfo;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Extracting,
    Upscaling,
    Encoding,
}

pub struct Report<'a> {
    to: &'a mut dyn FnMut(&VideoProgressInfo),
    total_stages: u32,
    session: Option<String>,
    /// Source frames, an estimate until the end.
    total: u64,
    per: u64,
    /// The bar never goes back.
    highest: f64,
    last: String,
}

impl<'a> Report<'a> {
    pub fn new(
        to: &'a mut dyn FnMut(&VideoProgressInfo),
        factor: u32,
        session: Option<String>,
        total: u64,
        per: u64,
    ) -> Report<'a> {
        Report {
            to,
            total_stages: if factor > 1 { 4 } else { 3 },
            session,
            total,
            per,
            highest: 0.0,
            last: String::new(),
        }
    }

    pub fn emit(&mut self, stage: Stage, fraction: f64, done: u64, chunk: u64, message: &str) {
        self.highest = self.highest.max(fraction.clamp(0.0, 1.0));
        if message == self.last {
            return;
        }
        self.last = message.to_string();
        let total = self.total.max(done);
        let chunks = if self.per == u64::MAX {
            1
        } else {
            total.div_ceil(self.per)
        };
        let (name, index) = match stage {
            Stage::Extracting => ("extracting", 1),
            Stage::Upscaling => ("upscaling", 2),
            Stage::Encoding => ("encoding", self.total_stages),
        };
        (self.to)(&VideoProgressInfo {
            stage: name.into(),
            stage_index: index,
            total_stages: self.total_stages,
            percent: (self.highest * 100.0).round(),
            completed_frames: done,
            total_frames: total,
            chunk: chunk as u32,
            total_chunks: chunks as u32,
            message: message.to_string(),
            session_id: self.session.clone(),
        });
    }

    /// `read` source frames were decoded, `done` are finished, `new` of them in
    /// this run.
    pub fn frames(&mut self, read: u64, done: u64, new: u64) {
        let total = self.total.max(done).max(1);
        if new == 0 {
            // A resumed job first reads past the finished segments.
            let part = (read.saturating_mul(100) / total).min(99);
            let message = format!("Extracting frames... {part}%");
            return self.emit(Stage::Extracting, 0.02, done, 0, &message);
        }
        let fraction = 0.02 + 0.93 * done as f64 / total as f64;
        let chunk = if self.per == u64::MAX {
            1
        } else {
            done.saturating_sub(1) / self.per + 1
        };
        let message = format!("Upscaling frames... {done}/{total}");
        self.emit(Stage::Upscaling, fraction, done, chunk, &message);
    }
}
