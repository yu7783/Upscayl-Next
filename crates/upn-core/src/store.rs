//! `settings.json`: the truth for all settings. Keys that this version does not
//! know are kept. The settings of the page are under `ui`, as the raw strings of
//! localStorage.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{Map, Value};

use crate::jobs::lock;
use crate::Result;

const FILE: &str = "settings.json";
const UI: &str = "ui";

pub struct Store {
    path: PathBuf,
    data: Mutex<Map<String, Value>>,
}

impl Store {
    pub fn open(data_dir: &Path) -> Store {
        let path = data_dir.join(FILE);
        let data = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|_| {
                // Kept for the user; the next change writes a new file.
                let _ = std::fs::copy(&path, path.with_extension("json.bak"));
                Map::new()
            }),
            Err(_) => Map::new(),
        };
        Store {
            path,
            data: Mutex::new(data),
        }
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
        lock(&self.data).get(key).cloned()
    }

    /// `None` removes the key.
    pub fn set(&self, key: &str, value: Option<Value>) -> Result<()> {
        let mut data = lock(&self.data);
        match value {
            Some(value) => {
                data.insert(key.to_string(), value);
            }
            None => {
                data.shift_remove(key);
            }
        }
        self.write(&data)
    }

    /// All settings of the page.
    pub fn ui(&self) -> Map<String, Value> {
        match lock(&self.data).get(UI) {
            Some(Value::Object(map)) => map.clone(),
            _ => Map::new(),
        }
    }

    /// Change one setting of the page. No value removes it; no key removes all.
    pub fn set_ui(&self, key: Option<&str>, value: Option<&str>) -> Result<()> {
        let mut data = lock(&self.data);
        let ui = data.entry(UI).or_insert_with(|| Value::Object(Map::new()));
        if !ui.is_object() {
            *ui = Value::Object(Map::new());
        }
        let Value::Object(map) = ui else {
            return Ok(());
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
        self.write(&data)
    }

    /// A setting of the page, parsed from its JSON text.
    fn ui_value(&self, key: &str) -> Option<Value> {
        let text = self.ui().get(key)?.as_str()?.to_string();
        serde_json::from_str(&text).ok()
    }

    pub fn custom_models_path(&self) -> Option<PathBuf> {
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
    fn a_damaged_file_is_kept_aside() {
        let folder = TempFolder::new("store-damaged");
        std::fs::write(folder.path().join(FILE), "{ broken").unwrap();
        let store = Store::open(folder.path());
        store.set("a", Some(json!(1))).unwrap();
        let backup = folder.path().join("settings.json.bak");
        assert_eq!(std::fs::read_to_string(backup).unwrap(), "{ broken");
    }
}
