//! The pipeline cache on disk. Drivers may crash on data that is not theirs or
//! is damaged, so only a file that passes every check reaches them.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

const MAGIC: &[u8; 8] = b"UPNPIPE1";
/// Far more than the shaders of this engine need.
const MAX_BYTES: u64 = 64 << 20;

/// What the data was made by. Any difference makes it useless.
#[derive(Debug, Clone, Copy)]
pub struct Key {
    pub vendor_id: u32,
    pub device_id: u32,
    pub driver_version: u32,
    pub uuid: [u8; 16],
}

pub struct CacheFile {
    path: PathBuf,
    key: Key,
    /// What the file holds, to write only when something is new.
    saved: RefCell<Vec<u8>>,
}

impl CacheFile {
    pub fn new(path: &Path, key: Key) -> CacheFile {
        CacheFile {
            path: path.to_path_buf(),
            key,
            saved: RefCell::default(),
        }
    }

    /// The saved data, unless the file is missing or cannot be trusted.
    pub fn load(&self) -> Option<Vec<u8>> {
        let size = std::fs::metadata(&self.path).ok()?;
        if !size.is_file() || size.len() > MAX_BYTES {
            return None;
        }
        let data = decode(&self.key, &std::fs::read(&self.path).ok()?)?;
        self.saved.replace(data.clone());
        Some(data)
    }

    /// Replaces the file in one step, so that a reader never sees half of it.
    pub fn save(&self, data: Vec<u8>) {
        if *self.saved.borrow() == data {
            return;
        }
        // Unique, as other processes and GPUs may save at the same time.
        static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let count = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut name = self.path.as_os_str().to_owned();
        name.push(format!(".{}-{count}.tmp", std::process::id()));
        let temporary = PathBuf::from(name);
        if let Some(folder) = self.path.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        let written = std::fs::write(&temporary, encode(&self.key, &data))
            .and_then(|()| std::fs::rename(&temporary, &self.path));
        match written {
            Ok(()) => drop(self.saved.replace(data)),
            Err(_) => drop(std::fs::remove_file(&temporary)),
        }
    }
}

/// FNV-1a: finds damage, which is all that is needed here.
fn checksum(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf2_9ce4_8422_2325, |sum, &byte| {
        (sum ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
    })
}

fn prefix(key: &Key) -> Vec<u8> {
    let mut bytes = MAGIC.to_vec();
    for value in [key.vendor_id, key.device_id, key.driver_version] {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes.extend_from_slice(&key.uuid);
    bytes
}

fn encode(key: &Key, data: &[u8]) -> Vec<u8> {
    let mut file = prefix(key);
    file.extend_from_slice(&(data.len() as u64).to_le_bytes());
    file.extend_from_slice(&checksum(data).to_le_bytes());
    file.extend_from_slice(data);
    file
}

fn decode(key: &Key, file: &[u8]) -> Option<Vec<u8>> {
    let rest = file.strip_prefix(prefix(key).as_slice())?;
    let (length, rest) = rest.split_first_chunk::<8>()?;
    let (sum, data) = rest.split_first_chunk::<8>()?;
    let whole = u64::from_le_bytes(*length) == data.len() as u64;
    (whole && u64::from_le_bytes(*sum) == checksum(data)).then(|| data.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: Key = Key {
        vendor_id: 0x1002,
        device_id: 0x15e7,
        driver_version: 7,
        uuid: [3; 16],
    };

    /// An empty folder of its own for one test.
    fn folder(test: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("upn-cache-{}-{test}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn round_trip() {
        let folder = folder("round-trip");
        let path = folder.join("new/pipelines.bin");
        assert_eq!(CacheFile::new(&path, KEY).load(), None);
        CacheFile::new(&path, KEY).save(vec![1, 2, 3]);
        assert_eq!(CacheFile::new(&path, KEY).load(), Some(vec![1, 2, 3]));
        // Replaces the old file and leaves nothing else behind.
        CacheFile::new(&path, KEY).save(vec![4; 100]);
        assert_eq!(CacheFile::new(&path, KEY).load(), Some(vec![4; 100]));
        assert_eq!(
            std::fs::read_dir(path.parent().unwrap()).unwrap().count(),
            1
        );
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn corrupt_files_are_ignored() {
        let good = encode(&KEY, &[9; 40]);
        assert_eq!(decode(&KEY, &good), Some(vec![9; 40]));
        for index in 0..good.len() {
            let mut bad = good.clone();
            bad[index] ^= 1;
            assert_eq!(decode(&KEY, &bad), None, "byte {index}");
        }
        let mut longer = good;
        longer.push(0);
        assert_eq!(decode(&KEY, &longer), None);
        assert_eq!(decode(&KEY, b"something else entirely"), None);
    }

    #[test]
    fn truncated_files_are_ignored() {
        let good = encode(&KEY, &[9; 40]);
        // Magic, key, length, checksum and then the data.
        assert_eq!(good.len(), 8 + 3 * 4 + 16 + 8 + 8 + 40);
        for length in 0..good.len() {
            assert_eq!(decode(&KEY, &good[..length]), None, "length {length}");
        }
    }

    #[test]
    fn other_devices_are_ignored() {
        let file = encode(&KEY, &[9; 40]);
        for other in [
            Key {
                vendor_id: 0x10de,
                ..KEY
            },
            Key {
                device_id: 1,
                ..KEY
            },
            Key {
                driver_version: 8,
                ..KEY
            },
            Key {
                uuid: [4; 16],
                ..KEY
            },
        ] {
            assert_eq!(decode(&other, &file), None, "{other:?}");
        }
    }

    #[test]
    fn failing_to_write_is_harmless() {
        let folder = folder("no-write");
        // A folder cannot be replaced by a file.
        let file = CacheFile::new(&folder, KEY);
        file.save(vec![1]);
        assert_eq!(file.load(), None);
        let mut temporary = folder.clone().into_os_string();
        temporary.push(format!(".{}-", std::process::id()));
        let left = std::fs::read_dir(std::env::temp_dir())
            .unwrap()
            .filter_map(|entry| entry.ok())
            .any(|entry| {
                let path = entry.path().into_os_string();
                path.to_string_lossy()
                    .starts_with(temporary.to_string_lossy().as_ref())
            });
        assert!(!left, "the temporary file is still there");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
