//! The settings of version 2, which lie in the localStorage of its Chromium
//! (`Local Storage\leveldb`). Read once, from a copy; the original stays.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;

use rusty_leveldb::{LdbIterator, Options, DB};
use serde_json::{Map, Value};

use crate::App;

/// Keys of the origin of version 2 are `_file://`, a zero byte, then the key.
const PREFIX: &[u8] = b"_file://\0";

/// Chromium writes a format byte and then UTF-16LE (0) or Latin-1 (1).
fn decode(bytes: &[u8]) -> Option<String> {
    let (&format, rest) = bytes.split_first()?;
    match format {
        0 if rest.len() % 2 == 0 => {
            let units: Vec<u16> = rest
                .chunks_exact(2)
                .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                .collect();
            Some(String::from_utf16_lossy(&units))
        }
        1 => Some(rest.iter().map(|&byte| char::from(byte)).collect()),
        _ => None,
    }
}

/// Version 2 once stored the GPU ids without quotes, which is not JSON.
fn repair(key: &str, value: String) -> String {
    let unquoted = !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_digit() || c.is_whitespace() || c == ',' || c == '-');
    if key == "gpuId" && unquoted {
        Value::String(value).to_string()
    } else {
        value
    }
}

fn read_database(folder: &Path) -> Result<Map<String, Value>, String> {
    let options = Options {
        create_if_missing: false,
        ..Default::default()
    };
    let mut database = DB::open(folder, options).map_err(|error| error.to_string())?;
    let mut entries = database.new_iter().map_err(|error| error.to_string())?;
    let mut settings = Map::new();
    while let Some((key, value)) = entries.next() {
        let Some(name) = key.strip_prefix(PREFIX).and_then(decode) else {
            continue;
        };
        if let Some(value) = decode(&value) {
            let value = repair(&name, value);
            settings.insert(name, value.into());
        }
    }
    Ok(settings)
}

/// The settings in the data folder of version 2; `None` if there are none.
pub fn read_v2(app: &App) -> Result<Option<Map<String, Value>>, String> {
    let source = app.paths.data.join("Local Storage").join("leveldb");
    if !source.is_dir() {
        return Ok(None);
    }
    let copy = app
        .temp
        .create(&app.paths.temp, "upscayl-settings-")
        .map_err(|error| error.to_string())?;
    for entry in std::fs::read_dir(&source).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        let name = entry.file_name();
        // The lock of a version 2 that still runs cannot be read.
        if name == "LOCK" || !entry.path().is_file() {
            continue;
        }
        std::fs::copy(entry.path(), copy.path().join(name)).map_err(|error| error.to_string())?;
    }
    // Damaged files must not take the app down.
    catch_unwind(AssertUnwindSafe(|| read_database(copy.path())))
        .unwrap_or_else(|_| Err("the database is damaged".into()))
        .map(Some)
}

/// Take over the settings of version 2 if this version has none yet. A failure
/// means the defaults and a line in the log.
pub(crate) fn first_start(app: &App) {
    if app.store.get("ui").is_some() || !app.store.usable() {
        return;
    }
    let result = read_v2(app).and_then(|settings| match settings {
        Some(settings) if !settings.is_empty() => {
            app.log(&format!(
                "Took over {} settings of version 2",
                settings.len()
            ));
            app.store
                .set("ui", Some(Value::Object(settings)))
                .map_err(|error| error.to_string())
        }
        _ => Ok(()),
    });
    if let Err(error) = result {
        app.log(&format!(
            "⚠️ Could not read the settings of version 2: {error}"
        ));
    }
}
