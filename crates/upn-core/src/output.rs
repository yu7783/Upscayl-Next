//! Result files: which name to use (with the index of results that version 2
//! and the command line share), writing under a temporary name, and temporary
//! folders that are removed again.

use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{json, Map, Value};

use crate::jobs::lock;
use crate::Result;

const INDEX_FILE: &str = "output-index.json";
const MAX_ENTRIES: usize = 5000;

/// The path as Node's `path.resolve` gives it: absolute, without "." and "..".
pub fn resolve_path(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut result = PathBuf::new();
    for part in absolute.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                result.pop();
            }
            other => result.push(other),
        }
    }
    result
}

/// The key of a file for comparisons: resolved, and lowercase on Windows.
pub fn path_key(path: &Path) -> String {
    let text = resolve_path(path).to_string_lossy().into_owned();
    if cfg!(windows) {
        text.to_lowercase()
    } else {
        text
    }
}

/// Node's `mtimeMs`.
pub fn mtime_ms(time: SystemTime) -> f64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(since) => since.as_secs() as f64 * 1000.0 + f64::from(since.subsec_nanos()) / 1e6,
        Err(before) => -before.duration().as_secs_f64() * 1000.0,
    }
}

/// `[{path,size,mtimeMs}]`, or none when a source cannot be read.
fn identify(sources: &[&Path]) -> Option<Value> {
    sources
        .iter()
        .map(|source| {
            let meta = std::fs::metadata(source).ok()?;
            Some(json!({
                "path": path_key(source),
                "size": meta.len(),
                "mtimeMs": mtime_ms(meta.modified().ok()?),
            }))
        })
        .collect::<Option<Vec<_>>>()
        .map(Value::Array)
}

/// JavaScript writes whole numbers without ".0", so numbers are compared by
/// value.
fn same_sources(a: &Value, b: &Value) -> bool {
    let (Some(a), Some(b)) = (a.as_array(), b.as_array()) else {
        return false;
    };
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a["path"] == b["path"]
                && ["size", "mtimeMs"]
                    .iter()
                    .all(|key| a[*key].as_f64().is_some() && a[*key].as_f64() == b[*key].as_f64())
        })
}

/// A missing or damaged file only means that nothing is known.
fn load(index_dir: &Path) -> Map<String, Value> {
    std::fs::read(index_dir.join(INDEX_FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn save(index_dir: &Path, file: &Path, sources: &Value) -> std::io::Result<()> {
    // Threads of one process must not lose each other's entries.
    static SAVING: Mutex<()> = Mutex::new(());
    let _saving = lock(&SAVING);
    let mut index = load(index_dir);
    let key = path_key(file);
    // Re-inserted at the end, so the oldest entries are dropped first.
    index.shift_remove(&key);
    index.insert(key, sources.clone());
    let excess = index.len().saturating_sub(MAX_ENTRIES);
    let old: Vec<String> = index.keys().take(excess).cloned().collect();
    for key in old {
        index.shift_remove(&key);
    }
    std::fs::create_dir_all(index_dir)?;
    let target = index_dir.join(INDEX_FILE);
    let temporary = index_dir.join(format!("{INDEX_FILE}.{}.tmp", std::process::id()));
    let written = std::fs::write(&temporary, Value::Object(index).to_string())
        .and_then(|()| rename(&temporary, &target));
    if written.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    written
}

#[derive(Debug, Clone)]
pub struct Resolved {
    pub file: PathBuf,
    /// `file` already is the result for these sources.
    pub reuse: bool,
    index_dir: PathBuf,
    sources: Option<Value>,
}

impl Resolved {
    /// Call after a successful run. A failure only affects the reuse later; it
    /// is returned for the log.
    pub fn record(&self) -> std::io::Result<()> {
        match &self.sources {
            Some(sources) => save(&self.index_dir, &self.file, sources),
            None => Ok(()),
        }
    }
}

pub struct ResolveOptions<'a> {
    /// Take an existing base file that has no record (results of older
    /// versions).
    pub reuse_unrecorded: bool,
    /// Numbered names that belong to other results of the same run.
    pub is_taken: &'a dyn Fn(&Path) -> bool,
}

impl Default for ResolveOptions<'_> {
    fn default() -> Self {
        ResolveOptions {
            reuse_unrecorded: true,
            is_taken: &|_| false,
        }
    }
}

/// Pick the output file for `sources`: `base`, or "name (1).ext", ... if the
/// earlier names belong to other sources. With `overwrite` it is always `base`.
pub fn resolve_output(
    index_dir: &Path,
    base: &Path,
    sources: &[&Path],
    overwrite: bool,
    options: ResolveOptions,
) -> Resolved {
    let sources = identify(sources);
    let result = |file: PathBuf, reuse: bool| Resolved {
        file,
        reuse,
        index_dir: index_dir.to_path_buf(),
        sources: sources.clone(),
    };
    if overwrite {
        return result(base.to_path_buf(), false);
    }
    let index = load(index_dir);
    let stem = base.file_stem().unwrap_or_default().to_string_lossy();
    let extension = base
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    let mut number = 0u32;
    loop {
        let file = if number == 0 {
            base.to_path_buf()
        } else {
            base.with_file_name(format!("{stem} ({number}){extension}"))
        };
        number += 1;
        if number > 1 && (options.is_taken)(&file) {
            continue;
        }
        if !file.exists() {
            return result(file, false);
        }
        match index.get(&path_key(&file)) {
            None if number == 1 && options.reuse_unrecorded => return result(file, true),
            Some(recorded) if sources.as_ref().is_some_and(|s| same_sources(recorded, s)) => {
                return result(file, true)
            }
            _ => {}
        }
    }
}

/// `folder/name`, with "_1", "_2", ... so an existing file is never replaced.
pub fn unique_path(folder: &Path, name: &str) -> PathBuf {
    let parsed = Path::new(name);
    let stem = parsed.file_stem().unwrap_or_default().to_string_lossy();
    let extension = parsed
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    let mut candidate = folder.join(name);
    let mut number = 1u32;
    while candidate.exists() {
        candidate = folder.join(format!("{stem}_{number}{extension}"));
        number += 1;
    }
    candidate
}

/// Rename, replacing the target. Virus scanners can hold a new file for a
/// moment.
pub fn rename(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut tries = 0;
    loop {
        match std::fs::rename(from, to) {
            Err(_) if tries < 10 && from.exists() => std::thread::sleep(Duration::from_millis(50)),
            result => return result,
        }
        tries += 1;
    }
}

/// Eight hex digits that differ between calls and processes.
fn unique_token() -> String {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    let mix = time
        ^ (u64::from(std::process::id()) << 32)
        ^ COUNT.fetch_add(1, Ordering::Relaxed).rotate_left(48);
    let hash = mix.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 32;
    format!("{hash:08x}")
}

/// A file that appears under its name only when it is complete. Write to
/// `path()`, then `commit`; dropping it removes what was written.
pub struct Staged {
    temporary: PathBuf,
    target: PathBuf,
}

impl Staged {
    /// The temporary file is in the folder of the target, with its extension, so
    /// that programs that look at the name pick the right format.
    pub fn new(target: &Path) -> Staged {
        let extension = target
            .extension()
            .map(|e| format!(".{}", e.to_string_lossy()))
            .unwrap_or_default();
        let name = format!(".upscayl-tmp-{}{extension}", unique_token());
        Staged {
            temporary: target.with_file_name(name),
            target: target.to_path_buf(),
        }
    }

    pub fn path(&self) -> &Path {
        &self.temporary
    }

    /// Replace the target with what was written. Fails for an empty or missing
    /// file.
    pub fn commit(self) -> Result<()> {
        let written = std::fs::metadata(&self.temporary).is_ok_and(|m| m.len() > 0);
        if !written {
            let name = self
                .target
                .file_name()
                .unwrap_or_default()
                .to_string_lossy();
            return Err(crate::Error::Failed(format!(
                "No output file was created: {name}"
            )));
        }
        rename(&self.temporary, &self.target)?;
        Ok(())
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        // Gone already after a commit.
        for _ in 0..10 {
            match std::fs::remove_file(&self.temporary) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                _ => break,
            }
        }
    }
}

type Folders = Arc<Mutex<BTreeSet<PathBuf>>>;

/// The temporary folders in use, which are removed when the app quits.
#[derive(Default, Clone)]
pub struct TempDirs(Folders);

/// Removed with everything in it when dropped.
pub struct TempDir {
    path: PathBuf,
    all: Folders,
}

impl TempDir {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        remove_folder(&self.path);
        lock(&self.all).remove(&self.path);
    }
}

fn remove_folder(path: &Path) {
    // A process that was just killed can hold a file a little longer.
    for _ in 0..5 {
        match std::fs::remove_dir_all(path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                std::thread::sleep(Duration::from_millis(100));
            }
            _ => break,
        }
    }
}

impl TempDirs {
    /// A new folder `parent/{prefix}{random}`.
    pub fn create(&self, parent: &Path, prefix: &str) -> Result<TempDir> {
        std::fs::create_dir_all(parent)?;
        loop {
            let path = parent.join(format!("{prefix}{}", unique_token()));
            match std::fs::create_dir(&path) {
                Ok(()) => {
                    lock(&self.0).insert(path.clone());
                    return Ok(TempDir {
                        path,
                        all: self.0.clone(),
                    });
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error.into()),
            }
        }
    }

    /// Remove all folders that are still there.
    pub fn remove_all(&self) {
        let folders: Vec<PathBuf> = lock(&self.0).iter().cloned().collect();
        for folder in folders {
            remove_folder(&folder);
            lock(&self.0).remove(&folder);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempFolder;

    fn write(path: &Path, text: &str) {
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn another_source_with_the_same_name_gets_its_own_result() {
        let folder = TempFolder::new("resolve");
        let root = folder.path();
        let (first, second) = (root.join("a.jpg"), root.join("b.jpg"));
        write(&first, "first");
        write(&second, "second!");
        let base = root.join("out.png");
        let resolve = |source: &Path| {
            resolve_output(root, &base, &[source], false, ResolveOptions::default())
        };
        let one = resolve(&first);
        assert_eq!((one.file.clone(), one.reuse), (base.clone(), false));
        write(&one.file, "result 1");
        one.record().unwrap();
        assert!(resolve(&first).reuse);
        let two = resolve(&second);
        assert_eq!(two.file, root.join("out (1).png"));
        write(&two.file, "result 2");
        two.record().unwrap();
        assert_eq!(resolve(&second).file, root.join("out (1).png"));
        assert!(resolve(&second).reuse);
        let forced = resolve_output(root, &base, &[&second], true, ResolveOptions::default());
        assert_eq!((forced.file, forced.reuse), (base.clone(), false));
        // A changed source is another source.
        write(&first, "changed contents");
        assert_eq!(resolve(&first).file, root.join("out (2).png"));
    }

    #[test]
    fn results_without_a_record_and_damaged_index_files() {
        let folder = TempFolder::new("unrecorded");
        let root = folder.path();
        let source = root.join("a.jpg");
        write(&source, "a");
        let base = root.join("out.png");
        write(&base, "from an older version");
        write(&root.join(INDEX_FILE), "{ damaged");
        let old = resolve_output(root, &base, &[&source], false, ResolveOptions::default());
        assert!(old.reuse);
        let strict = ResolveOptions {
            reuse_unrecorded: false,
            is_taken: &|file| file.ends_with("out (1).png"),
        };
        let other = resolve_output(root, &base, &[&source], false, strict);
        assert_eq!(other.file, root.join("out (2).png"));
        // A missing source records nothing.
        let missing = root.join("gone.jpg");
        let none = resolve_output(root, &base, &[&missing], true, ResolveOptions::default());
        none.record().unwrap();
        assert_eq!(
            std::fs::read_to_string(root.join(INDEX_FILE)).unwrap(),
            "{ damaged"
        );
    }

    #[test]
    fn an_index_of_version_2_is_understood() {
        let folder = TempFolder::new("v2-index");
        let root = folder.path();
        let source = root.join("a.jpg");
        write(&source, "abc");
        let time = UNIX_EPOCH + Duration::from_millis(1_700_000_000_000);
        std::fs::File::options()
            .write(true)
            .open(&source)
            .unwrap()
            .set_modified(time)
            .unwrap();
        let base = root.join("out (x).png");
        write(&base, "result");
        // As JSON.stringify writes it: no ".0" after whole numbers.
        let text = json!({ path_key(&base): [
            {"path": path_key(&source), "size": 3, "mtimeMs": 1_700_000_000_000u64}
        ]});
        write(&root.join(INDEX_FILE), &text.to_string());
        let found = resolve_output(
            root,
            &base,
            &[&source],
            false,
            ResolveOptions {
                reuse_unrecorded: false,
                ..Default::default()
            },
        );
        assert!(found.reuse);
    }

    #[test]
    fn results_appear_only_when_complete_and_folders_are_removed() {
        let folder = TempFolder::new("staged");
        let target = folder.path().join("out.png");
        write(&target, "old");
        let staged = Staged::new(&target);
        assert_eq!(staged.path().extension().unwrap(), "png");
        write(staged.path(), "half");
        drop(staged);
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "old");
        assert!(Staged::new(&target).commit().is_err());
        let staged = Staged::new(&target);
        write(staged.path(), "new");
        staged.commit().unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "new");
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1);

        assert_eq!(
            unique_path(folder.path(), "out.png"),
            folder.path().join("out_1.png")
        );

        let folders = TempDirs::default();
        let one = folders.create(folder.path(), "upscayl-roi-").unwrap();
        let two = folders.create(folder.path(), "upscayl-roi-").unwrap();
        write(&two.path().join("x"), "x");
        let (first, second) = (one.path().to_path_buf(), two.path().to_path_buf());
        drop(one);
        assert!(!first.exists() && second.exists());
        folders.remove_all();
        assert!(!second.exists());
    }
}
