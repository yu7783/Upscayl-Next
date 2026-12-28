//! The entries of the Explorer context menu, with the keys of version 2, which
//! its uninstallers know.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};

use super::dialogs::VIDEOS;
use crate::channels;
use crate::dispatch::{answer, Handler};
use crate::jobs::lock;
use crate::process;
use crate::types::ExplorerMenuStatus;
use crate::App;

const KEY: &str = "UpscaylNext";
const CLASSES: &str = "HKEY_CURRENT_USER\\Software\\Classes";
const ENABLED: &str = "explorer-menu";
const WRITTEN: &str = "explorer-menu-written";
/// The uninstallers of version 3 (NSIS) and of version 2.
const UNINSTALLERS: [&str; 3] = [
    "uninstall.exe",
    "uninstall.ps1",
    "Uninstall Upscayl-Next.exe",
];

/// Lines of uninstall.ps1 that remove what the app itself added to the system.
pub const UNINSTALL_CLEANUP: [&str; 8] = [
    "# Entries in the Explorer menu.",
    "$classes = 'HKCU:\\Software\\Classes'",
    "Get-ChildItem -LiteralPath \"$classes\\SystemFileAssociations\" | ForEach-Object {",
    "  Remove-Item -LiteralPath (Join-Path $_.PSPath 'shell\\UpscaylNext') -Recurse -Force",
    "}",
    "Remove-Item -LiteralPath \"$classes\\Directory\\shell\\UpscaylNext\" -Recurse -Force",
    "# FFmpeg that was downloaded by the app.",
    "Remove-Item -LiteralPath (Join-Path $env:APPDATA 'Upscayl-Next\\ffmpeg') -Recurse -Force",
];

pub fn keys() -> Vec<String> {
    ["png", "jpg", "jpeg", "jfif", "webp", "cbz"]
        .iter()
        .chain(&VIDEOS)
        .map(|kind| format!("{CLASSES}\\SystemFileAssociations\\.{kind}\\shell\\{KEY}"))
        .chain([format!("{CLASSES}\\Directory\\shell\\{KEY}")])
        .collect()
}

/// A line break would start a new line of the .reg file.
fn quote(value: &str) -> String {
    let value: String = value.chars().filter(|c| !c.is_control()).collect();
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The content of a .reg file that adds the entries (program and label), or
/// removes them.
pub fn registry_file(entry: Option<(&str, &str)>) -> String {
    let mut lines = vec![
        "Windows Registry Editor Version 5.00".to_string(),
        String::new(),
    ];
    for key in keys() {
        lines.extend([format!("[-{key}]"), String::new()]);
        let Some((exe, label)) = entry else { continue };
        lines.extend([
            format!("[{key}]"),
            format!("@={}", quote(label)),
            format!("\"Icon\"={}", quote(exe)),
            String::new(),
            format!("[{key}\\command]"),
            format!("@={}", quote(&format!("\"{exe}\" \"%1\""))),
            String::new(),
        ]);
    }
    lines.join("\r\n")
}

/// The cleanup added to an uninstaller of version 2.0.3 or older, which an
/// update inside the app leaves in place. `None` when nothing has to change.
pub fn upgrade_uninstaller(script: &str) -> Option<String> {
    const ANCHOR: &str = "# This script lies inside the folder";
    if script.contains(UNINSTALL_CLEANUP[0]) || !script.contains(ANCHOR) {
        return None;
    }
    let block = UNINSTALL_CLEANUP.join("\r\n");
    Some(script.replacen(ANCHOR, &format!("{block}\r\n{ANCHOR}"), 1))
}

/// Upgrade `uninstall.ps1` in the install folder, if there is one.
pub(super) fn update_uninstaller(app: &App, install: &Path) {
    let file = install.join("uninstall.ps1");
    // Bytes of another encoding must not be rewritten.
    let Ok(script) = std::fs::read_to_string(&file) else {
        return;
    };
    if let Some(upgraded) = upgrade_uninstaller(&script) {
        if let Err(error) = std::fs::write(&file, upgraded) {
            app.log(&format!("⚠️ Could not update the uninstaller: {error}"));
        }
    }
}

/// Runs reg.exe with these arguments.
pub type Reg<'a> = &'a dyn Fn(&[String]) -> Result<(), String>;

fn run_reg(args: &[String]) -> Result<(), String> {
    let mut command = process::command(process::system_tool("reg.exe"));
    command.args(args);
    let output =
        process::run(command, Duration::from_secs(30), None).map_err(|error| error.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!("reg.exe failed: {}", output.stderr_text().trim()))
    }
}

fn import(app: &App, content: &str, reg: Reg) -> Result<(), String> {
    let folder = app
        .temp
        .create(&app.paths.temp, "upscayl-menu-")
        .map_err(|error| error.to_string())?;
    let file = folder.path().join("menu.reg");
    // Registry files are UTF-16 with a byte order mark.
    let bytes: Vec<u8> = std::iter::once(0xfeff)
        .chain(content.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    std::fs::write(&file, bytes).map_err(|error| error.to_string())?;
    reg(&["import".into(), file.to_string_lossy().into_owned()])
}

/// One request at a time: the last one decides what the menu says.
#[derive(Default)]
struct Order(Mutex<()>);

/// Bring the menu entries in line with the setting, the path and the language.
/// Only for an installed app on Windows (`supported`).
pub fn sync(
    app: &App,
    label: &str,
    enabled: Option<bool>,
    supported: bool,
    reg: Reg,
) -> Result<ExplorerMenuStatus, String> {
    let order = app.state::<Order>();
    let _one = lock(&order.0);
    if !supported {
        return Ok(ExplorerMenuStatus::default());
    }
    let install = app.paths.exe.parent().unwrap_or(Path::new(""));
    update_uninstaller(app, install);
    let save = |key: &str, value: Option<Value>| {
        app.store
            .set(key, value)
            .map_err(|error| format!("Could not save the settings: {error}"))
    };
    if let Some(enabled) = enabled {
        save(ENABLED, Some(json!(enabled)))?;
    }
    // The portable ZIP must not leave traces behind unless asked to.
    let wanted = app
        .store
        .get(ENABLED)
        .and_then(|value| value.as_bool())
        .unwrap_or_else(|| UNINSTALLERS.iter().any(|name| install.join(name).exists()));
    let written = app.store.get(WRITTEN);
    let result = (|| {
        if wanted {
            let exe = app.paths.exe.to_string_lossy();
            let content = registry_file(Some((&exe, label)));
            let up_to_date = written.as_ref().and_then(Value::as_str) == Some(&content)
                && reg(&["query".into(), keys().swap_remove(0)]).is_ok();
            if !up_to_date {
                import(app, &content, reg)?;
                save(WRITTEN, Some(json!(content)))?;
            }
        } else if written.is_some() {
            import(app, &registry_file(None), reg)?;
            save(WRITTEN, None)?;
        }
        Ok::<(), String>(())
    })();
    if let Err(error) = result {
        app.log(&format!("⚠️ Could not update the Explorer menu: {error}"));
        // Only a change that the user asked for reports its failure.
        if enabled.is_some() {
            return Err(error);
        }
    }
    Ok(ExplorerMenuStatus {
        supported: true,
        enabled: wanted,
    })
}

fn sync_menu(app: &Arc<App>, payload: Value) -> Result<Value, String> {
    let supported = cfg!(windows) && super::is_packaged(&app.paths);
    let label = payload["label"]
        .as_str()
        .unwrap_or("Upscale with Upscayl-Next");
    answer(sync(
        app,
        label,
        payload["enabled"].as_bool(),
        supported,
        &run_reg,
    )?)
}

pub(super) fn handlers() -> Vec<(&'static str, Handler)> {
    vec![(channels::SYNC_EXPLORER_MENU, Handler::Invoke(sync_menu))]
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_label_cannot_add_lines_to_the_registry_file() {
        let file = super::registry_file(Some(("C:\\a.exe", "x\r\n[HKEY_CURRENT_USER\\y]")));
        assert!(!file.contains("\n[HKEY_CURRENT_USER\\y]"));
    }
}
