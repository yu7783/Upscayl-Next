//! `logs/main.log` in the data folder. Writing never fails the caller.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;

/// A log that grew larger than this is put aside at the next start.
const LIMIT: u64 = 5 * 1024 * 1024;

pub struct LogFile(Mutex<Option<File>>);

impl LogFile {
    pub fn open(data: &Path) -> LogFile {
        let folder = data.join("logs");
        let _ = fs::create_dir_all(&folder);
        let path = folder.join("main.log");
        if fs::metadata(&path).is_ok_and(|found| found.len() > LIMIT) {
            let _ = fs::rename(&path, folder.join("main.old.log"));
        }
        let file = OpenOptions::new().create(true).append(true).open(path).ok();
        LogFile(Mutex::new(file))
    }

    pub fn write(&self, line: &str) {
        // A panic elsewhere must not silence the log.
        let mut file = self.0.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(file) = file.as_mut() {
            let _ = writeln!(file, "[{}] {line}", now());
        }
    }
}

#[cfg(windows)]
fn now() -> String {
    crate::system::local_time()
}

#[cfg(not(windows))]
fn now() -> String {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.map_or(0, |time| time.as_secs()).to_string()
}
