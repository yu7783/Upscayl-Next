//! Saved sessions of resumable jobs: one folder per job with its manifest and
//! finished segments. The folder stays after a stop or an error.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::jobs::{lock, JobContext};
use crate::types::VideoSessionManifest;
use crate::{App, Error, Result};

/// Version of the manifest.
pub const VERSION: u32 = 3;
/// Changes when finished segments of an earlier build no longer match new ones.
pub const PIPELINE: u32 = 1;
/// Unfinished folders without a manifest are removed after this long.
const ORPHAN_AGE: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Default)]
pub struct Sessions {
    held: Mutex<HashSet<String>>,
    freed: Condvar,
    cleaned: std::sync::OnceLock<()>,
}

/// Holds a session, so that a resume right after a stop does not share the
/// folder with the run that is still cleaning up.
pub struct Held {
    sessions: Arc<Sessions>,
    id: String,
}

impl Drop for Held {
    fn drop(&mut self) {
        lock(&self.sessions.held).remove(&self.id);
        self.sessions.freed.notify_all();
    }
}

pub fn hold(app: &App, id: &str, job: Option<&JobContext>) -> Result<Held> {
    let sessions = app.state::<Sessions>();
    let mut held = lock(&sessions.held);
    while held.contains(id) {
        if let Some(job) = job {
            job.check()?;
        }
        held = sessions
            .freed
            .wait_timeout(held, Duration::from_millis(100))
            .unwrap_or_else(PoisonError::into_inner)
            .0;
    }
    held.insert(id.to_string());
    drop(held);
    Ok(Held {
        sessions,
        id: id.to_string(),
    })
}

pub fn root(app: &App) -> PathBuf {
    app.paths.data.join("video-sessions")
}

/// `vid_<milliseconds>_<hex>`; the milliseconds of the id.
fn id_time(id: &str) -> Option<u64> {
    let (time, random) = id.strip_prefix("vid_")?.split_once('_')?;
    let hex = !random.is_empty()
        && random
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    let digits = !time.is_empty() && time.bytes().all(|b| b.is_ascii_digit());
    (hex && digits).then(|| time.parse().ok()).flatten()
}

/// The folder of a session. Refuses anything that is not an id: "" or ".."
/// would make discard delete everything.
pub fn folder(app: &App, id: &str) -> Result<PathBuf> {
    match id_time(id) {
        Some(_) => Ok(root(app).join(id)),
        None => Err(Error::Failed(format!("Invalid video session id: {id}"))),
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

pub fn new_id() -> String {
    let time = now_ms();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    let mix = u64::from(nanos) ^ (u64::from(std::process::id()) << 32);
    let hash = mix.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 40;
    format!("vid_{time}_{hash:06x}")
}

fn valid(manifest: &VideoSessionManifest, id: &str) -> bool {
    let rate = |text: &str| {
        let parts: Vec<&str> = text.split('/').collect();
        parts.len() <= 2
            && parts.iter().all(|p| {
                !p.is_empty() && p.parse::<f64>().is_ok_and(|v| v >= 0.0) && !p.contains('e')
            })
            && parts
                .iter()
                .all(|p| p.bytes().all(|b| b.is_ascii_digit() || b == b'.'))
    };
    let counts = manifest.version.is_some()
        || (manifest.total_frames > 0
            && manifest.chunk_size > 0
            && manifest.total_chunks == manifest.total_frames.div_ceil(manifest.chunk_size)
            && manifest
                .completed_chunks
                .iter()
                .all(|&c| c <= manifest.total_chunks));
    manifest.session_id == id
        && !manifest.input_video.is_empty()
        && !manifest.output_base_path.is_empty()
        && !manifest.model.is_empty()
        && rate(&manifest.fps_rational)
        && matches!(manifest.frame_interpolation, 0 | 1 | 2 | 4)
        && manifest.completed_chunks.iter().all(|&c| c >= 1)
        && counts
}

/// None when there is no manifest or it cannot be trusted.
pub fn load(app: &App, id: &str) -> Option<VideoSessionManifest> {
    let path = folder(app, id).ok()?.join("manifest.json");
    let bytes = std::fs::read(path).ok()?;
    let mut manifest: VideoSessionManifest = serde_json::from_slice(&bytes).ok()?;
    manifest.legacy = manifest.version != Some(VERSION);
    valid(&manifest, id).then_some(manifest)
}

pub fn save(folder: &Path, manifest: &mut VideoSessionManifest) -> Result<()> {
    manifest.updated_at = now_ms() as f64;
    let text = serde_json::to_vec_pretty(manifest).map_err(std::io::Error::from)?;
    let temporary = folder.join("manifest.json.tmp");
    let mut file = std::fs::File::create(&temporary)?;
    std::io::Write::write_all(&mut file, &text)?;
    // Before the rename: a power cut must not leave an empty manifest, which
    // would lose the whole session.
    file.sync_all()?;
    drop(file);
    crate::output::rename(&temporary, &folder.join("manifest.json"))?;
    Ok(())
}

/// Sessions whose video is still there, the newest first.
pub fn list(app: &App) -> Vec<VideoSessionManifest> {
    remove_orphans_once(app);
    let Ok(entries) = std::fs::read_dir(root(app)) else {
        return Vec::new();
    };
    let mut found: Vec<VideoSessionManifest> = entries
        .flatten()
        .filter_map(|entry| load(app, &entry.file_name().to_string_lossy()))
        .filter(|manifest| Path::new(&manifest.input_video).is_file())
        .collect();
    found.sort_by(|a, b| b.updated_at.total_cmp(&a.updated_at));
    found
}

/// Remove the folder of a session; true also when there is none.
pub fn discard(app: &App, id: &str) -> bool {
    let Ok(path) = folder(app, id) else {
        return false;
    };
    let Ok(_held) = hold(app, id, None) else {
        return false;
    };
    remove_folder(&path)
}

pub fn remove_folder(path: &Path) -> bool {
    // A process that was just killed can hold a file a little longer.
    for _ in 0..10 {
        match std::fs::remove_dir_all(path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                std::thread::sleep(Duration::from_millis(100));
            }
            _ => return true,
        }
    }
    false
}

/// Folders of runs that ended before they wrote a manifest. Done once, before
/// the first use of the sessions.
pub fn remove_orphans_once(app: &App) {
    app.state::<Sessions>().cleaned.get_or_init(|| {
        let Ok(entries) = std::fs::read_dir(root(app)) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let old = id_time(&name)
                .is_some_and(|time| now_ms().saturating_sub(time) > ORPHAN_AGE.as_millis() as u64);
            if old && !entry.path().join("manifest.json").is_file() {
                remove_folder(&entry.path());
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{self, TempFolder};

    #[test]
    fn bad_ids_are_refused_and_orphans_removed() {
        let temp = TempFolder::new("sessions");
        let (app, _host) = testing::app(temp.path());
        let old = root(&app).join("vid_1000_ab12");
        let young = root(&app).join(new_id());
        let other = root(&app).join("notes");
        for folder in [&old, &young, &other] {
            std::fs::create_dir_all(folder).unwrap();
        }
        for id in ["", "..", "vid_1_../x", "vid__ab", "vid_1_XY"] {
            assert!(folder(&app, id).is_err(), "{id}");
            assert!(!discard(&app, id), "{id}");
        }
        assert!(list(&app).is_empty());
        assert!(!old.exists() && young.exists() && other.exists());
        assert!(discard(&app, "vid_5_ff"));
    }
}
