//! `settings.json`: the truth for all settings. Keys that this version does not
//! know are kept. The settings of the page are under `ui`, as the raw strings of
//! localStorage.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use serde_json::{Map, Value};

use crate::jobs::lock;
use crate::Result;

const FILE: &str = "settings.json";
const UI: &str = "ui";
/// Set while the settings of version 2 could not be read yet.
pub(crate) const IMPORT_PENDING: &str = "v2-import-pending";

pub struct Store {
    path: PathBuf,
    /// `None` while there is a file that could not be read: nothing may be
    /// written over it.
    data: Mutex<Option<Map<String, Value>>>,
    /// Replaces the custom models folder of the settings, for the command line.
    models: std::sync::OnceLock<Option<PathBuf>>,
}

/// The settings of the file. `None` if it exists but cannot be read, or is
/// damaged and no copy of it could be kept.
fn load(path: &Path) -> Option<Map<String, Value>> {
    // Virus scanners and backups hold a file for a moment.
    for attempt in 0..5 {
        match std::fs::read(path) {
            Ok(bytes) => {
                return match serde_json::from_slice(&bytes) {
                    Ok(data) => Some(data),
                    // Kept for the user; the next change writes a new file.
                    Err(_) => std::fs::copy(path, path.with_extension("json.bad"))
                        .ok()
                        .map(|_| Map::new()),
                };
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some(Map::new()),
            Err(_) if attempt < 4 => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => {}
        }
    }
    None
}

impl Store {
    pub fn open(data_dir: &Path) -> Store {
        let path = data_dir.join(FILE);
        let data = Mutex::new(load(&path));
        Store {
            path,
            data,
            models: Default::default(),
        }
    }

    /// False while the settings on disk cannot be read.
    pub fn usable(&self) -> bool {
        lock(&self.data).is_some()
    }

    /// Read the settings, again if that failed before.
    fn read<T>(&self, get: impl FnOnce(&Map<String, Value>) -> T) -> T {
        let mut data = lock(&self.data);
        if data.is_none() {
            *data = load(&self.path);
        }
        match &*data {
            Some(data) => get(data),
            None => get(&Map::new()),
        }
    }

    fn change(&self, change: impl FnOnce(&mut Map<String, Value>)) -> Result<()> {
        let mut data = lock(&self.data);
        if data.is_none() {
            *data = load(&self.path);
        }
        let Some(data) = &mut *data else {
            return Err(crate::Error::failed(
                "The settings file cannot be read, so it is not replaced.",
            ));
        };
        change(data);
        self.write(data)
    }

    fn write(&self, data: &Map<String, Value>) -> Result<()> {
        if let Some(folder) = self.path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let temporary = self
            .path
            .with_extension(format!("json.{}.tmp", std::process::id()));
        let text = serde_json::to_vec_pretty(data).map_err(std::io::Error::from)?;
        // On disk before it gets the name: a power cut must not leave the
        // settings empty.
        let written = std::fs::File::create(&temporary)
            .and_then(|mut file| {
                file.write_all(&text)?;
                file.sync_all()
            })
            .and_then(|()| crate::output::rename(&temporary, &self.path));
        if written.is_err() {
            let _ = std::fs::remove_file(&temporary);
        }
        Ok(written?)
    }

    /// A value of the app itself (not of the page).
    pub fn get(&self, key: &str) -> Option<Value> {
        self.read(|data| data.get(key).cloned())
    }

    /// `None` removes the key.
    pub fn set(&self, key: &str, value: Option<Value>) -> Result<()> {
        self.change(|data| match value {
            Some(value) => {
                data.insert(key.to_string(), value);
            }
            None => {
                data.shift_remove(key);
            }
        })
    }

    /// Add the settings of the page that are not there yet and end a pending
    /// import, in one write. Returns how many were added.
    pub(crate) fn take_over(&self, settings: Map<String, Value>) -> Result<usize> {
        let mut taken = 0;
        self.change(|data| {
            data.shift_remove(IMPORT_PENDING);
            let ui = data.entry(UI).or_insert_with(|| Value::Object(Map::new()));
            if !ui.is_object() {
                *ui = Value::Object(Map::new());
            }
            let Value::Object(map) = ui else {
                return;
            };
            for (key, value) in settings {
                map.entry(key).or_insert_with(|| {
                    taken += 1;
                    value
                });
            }
        })?;
        Ok(taken)
    }

    /// All settings of the page.
    pub fn ui(&self) -> Map<String, Value> {
        match self.get(UI) {
            Some(Value::Object(map)) => map,
            _ => Map::new(),
        }
    }

    /// Change one setting of the page. No value removes it; no key removes all.
    pub fn set_ui(&self, key: Option<&str>, value: Option<&str>) -> Result<()> {
        self.change(|data| {
            // After a reset the settings of version 2 must not come back.
            if key.is_none() {
                data.shift_remove(IMPORT_PENDING);
            }
            let ui = data.entry(UI).or_insert_with(|| Value::Object(Map::new()));
            if !ui.is_object() {
                *ui = Value::Object(Map::new());
            }
            let Value::Object(map) = ui else {
                return;
            };
            match (key, value) {
                (Some(key), Some(value)) => {
                    map.insert(key.to_string(), value.into());
                }
                (Some(key), None) => {
                    map.shift_remove(key);
                }
                (None, _) => map.clear(),
            }
        })
    }

    /// A setting of the page, parsed from its JSON text.
    fn ui_value(&self, key: &str) -> Option<Value> {
        let text = self.ui().get(key)?.as_str()?.to_string();
        serde_json::from_str(&text).ok()
    }

    /// Use this folder of custom models, or none, instead of the one of the
    /// settings. Only the first call counts.
    pub fn set_custom_models(&self, folder: Option<PathBuf>) {
        let _ = self.models.set(folder);
    }

    pub fn custom_models_path(&self) -> Option<PathBuf> {
        if let Some(folder) = self.models.get() {
            return folder.clone();
        }
        match self.ui_value("customModelsPath")? {
            Value::String(path) if !path.is_empty() => Some(path.into()),
            _ => None,
        }
    }

    pub fn notifications_off(&self) -> bool {
        self.ui_value("turnOffNotifications") == Some(Value::Bool(true))
    }

    /// On unless switched off.
    pub fn auto_update(&self) -> bool {
        self.ui_value("autoUpdate") != Some(Value::Bool(false))
    }

    /// The language code of the page; "en" when none was chosen.
    pub fn language(&self) -> String {
        match self.ui_value("language") {
            Some(Value::String(code)) if !code.is_empty() => code,
            _ => "en".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::testing::TempFolder;

    #[test]
    fn unknown_keys_stay_and_page_settings_are_read() {
        let folder = TempFolder::new("store");
        std::fs::write(
            folder.path().join(FILE),
            r#"{"explorer-menu":true,"later":{"a":1}}"#,
        )
        .unwrap();
        let store = Store::open(folder.path());
        assert!(store.custom_models_path().is_none() && store.auto_update());
        assert_eq!(store.language(), "en");
        store
            .set_ui(Some("customModelsPath"), Some(r#""D:\\x\\models""#))
            .unwrap();
        store
            .set_ui(Some("turnOffNotifications"), Some("true"))
            .unwrap();
        store.set_ui(Some("autoUpdate"), Some("false")).unwrap();
        store.set_ui(Some("language"), Some("\"ja\"")).unwrap();
        store.set_ui(Some("theme"), Some("dark")).unwrap();

        let again = Store::open(folder.path());
        assert_eq!(
            again.custom_models_path(),
            Some(PathBuf::from("D:\\x\\models"))
        );
        assert!(again.notifications_off() && !again.auto_update());
        assert_eq!(again.language(), "ja");
        assert_eq!(again.ui()["theme"], json!("dark"));
        assert_eq!(again.get("explorer-menu"), Some(json!(true)));
        assert_eq!(again.get("later"), Some(json!({"a":1})));
        again.set_ui(Some("theme"), None).unwrap();
        assert!(!again.ui().contains_key("theme"));
        again.set_ui(None, None).unwrap();
        assert!(again.ui().is_empty() && again.get("later").is_some());
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_not_replaced() {
        let folder = TempFolder::new("store-unreadable");
        // Reading a folder fails with something other than "not found".
        let path = folder.path().join(FILE);
        std::fs::create_dir(&path).unwrap();
        let store = Store::open(folder.path());
        assert!(!store.usable() && store.set("a", Some(json!(1))).is_err());
        // Read again once it can be.
        std::fs::remove_dir(&path).unwrap();
        std::fs::write(&path, r#"{"b":2}"#).unwrap();
        store.set("a", Some(json!(1))).unwrap();
        assert_eq!(Store::open(folder.path()).get("b"), Some(json!(2)));
    }

    #[test]
    fn a_damaged_file_is_kept_aside() {
        let folder = TempFolder::new("store-damaged");
        std::fs::write(folder.path().join(FILE), "{ broken").unwrap();
        let store = Store::open(folder.path());
        store.set("a", Some(json!(1))).unwrap();
        let backup = folder.path().join("settings.json.bad");
        assert_eq!(std::fs::read_to_string(backup).unwrap(), "{ broken");
    }
}
