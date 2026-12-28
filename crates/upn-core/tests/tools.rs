//! Downloads, dialogs, pasted pictures, models, the Explorer menu and the
//! settings of version 2.

mod tools_common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use tools_common::{sha256, Fake};
use upn_core::testing::{self, Call, RecordingHost, TempFolder};
use upn_core::tools::{self, download};
use upn_core::{channels, App};

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn fetch(fake: &Arc<Fake>, url: &str, dest: &Path, hash: &str) -> Result<(), String> {
    download::download_from(&fake.web(), url, dest, hash, &mut |_, _| {}, &|| false)
}

#[test]
fn a_download_appears_only_complete_and_unchanged() {
    let folder = TempFolder::new("tools-download");
    let dest = folder.path().join("model.bin");
    let fake = Fake::new();
    fake.redirect("https://a/x", "/y");
    fake.file("https://a/y", "data");
    let mut seen = Vec::new();
    download::download_from(
        &fake.web(),
        "https://a/x",
        &dest,
        &sha256(b"data"),
        &mut |done, total| seen.push((done, total)),
        &|| false,
    )
    .unwrap();
    assert_eq!(std::fs::read(&dest).unwrap(), b"data");
    assert_eq!(seen.last(), Some(&(4, 4)));

    fake.file("https://a/y", "evil");
    assert_eq!(
        fetch(&fake, "https://a/x", &dest, &sha256(b"data")),
        Err("The downloaded file is damaged or was modified: model.bin. Please try again.".into())
    );
    assert_eq!(std::fs::read(&dest).unwrap(), b"data");
    assert_eq!(names(folder.path()), ["model.bin"]);

    let cancelled = download::download_from(
        &fake.web(),
        "https://a/y",
        &dest,
        &sha256(b"evil"),
        &mut |_, _| {},
        &|| true,
    );
    assert!(cancelled.unwrap_err().contains("abort"));
}

#[test]
fn only_https_and_five_redirects() {
    let folder = TempFolder::new("tools-redirects");
    let dest = folder.path().join("f");
    let fake = Fake::new();
    let hash = sha256(b"x");
    assert_eq!(
        fetch(&fake, "http://a/f", &dest, &hash),
        Err("Refusing to download over an insecure link: http://a/f".into())
    );
    fake.redirect("https://a/down", "http://a/f");
    assert!(fetch(&fake, "https://a/down", &dest, &hash)
        .unwrap_err()
        .contains("insecure"));
    assert!(!fake.asked.lock().unwrap().contains(&"http://a/f".into()));
    for i in 0..6 {
        fake.redirect(&format!("https://a/{i}"), &format!("{}", i + 1));
    }
    fake.file("https://a/6", "x");
    fetch(&fake, "https://a/1", &dest, &hash).unwrap();
    assert_eq!(
        fetch(&fake, "https://a/0", &dest, &hash),
        Err("HTTP 302 while downloading https://a/5".into())
    );
    assert_eq!(
        fetch(&fake, "https://a/none", &dest, &hash),
        Err("HTTP 404 while downloading https://a/none".into())
    );
}

/// The catalogue of the page, read from its TypeScript.
fn typescript_catalog() -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../common/model-catalog.ts");
    let source = std::fs::read_to_string(path).unwrap().replace('\r', "");
    let base = source
        .split("UPSCAYL_CUSTOM_MODELS_RAW =")
        .nth(1)
        .and_then(|rest| rest.split('"').nth(1))
        .unwrap();
    let start = source
        .find("MODEL_CATALOG: CatalogModelEntry[] = [")
        .unwrap();
    let body = &source[start..];
    let body = &body[body.find("= [").unwrap() + 2..body.find("\n];").unwrap() + 2];
    let mut json = String::new();
    for line in body.lines() {
        let line = line
            .trim()
            .replace("${UPSCAYL_CUSTOM_MODELS_RAW}", base)
            .replace('`', "\"");
        // `key: value` becomes `"key": value`.
        match line.split_once(':') {
            Some((key, rest)) if key.chars().all(|c| c.is_ascii_alphanumeric()) => {
                json.push_str(&format!("\"{key}\":{rest}"));
            }
            _ => json.push_str(&line),
        }
        json.push(' ');
    }
    // Trailing commas.
    for end in ['}', ']'] {
        json = json.replace(&format!(", {end}"), &format!(" {end}"));
    }
    serde_json::from_str(&json).unwrap()
}

fn answer(app: &Arc<App>, channel: &str, payload: Value) -> Value {
    app.invoke(channel, payload).unwrap()
}

#[test]
fn the_model_manager_installs_the_catalogue_of_the_page() {
    let folder = TempFolder::new("tools-models");
    let (app, host) = testing::app(folder.path());
    let listed = answer(&app, channels::MODEL_MANAGER_LIST, Value::Null);
    let fallback = app.paths.data.join("custom-models");
    assert_eq!(listed["modelsDir"], json!(fallback.to_str()));
    let mut entries = listed["entries"].as_array().unwrap().clone();
    for entry in &mut entries {
        let entry = entry.as_object_mut().unwrap();
        assert_eq!(entry.remove("installed"), Some(json!(false)));
        entry.remove("installedFiles");
        // Whole sizes are written as whole numbers by the page.
        let size = entry["sizeMB"].as_f64().unwrap() as u64;
        entry.insert("sizeMB".into(), size.into());
    }
    assert_eq!(Value::Array(entries), typescript_catalog());

    let fake = Fake::new();
    let catalog = typescript_catalog();
    let entry = &catalog[0];
    for file in entry["files"].as_array().unwrap() {
        fake.file(file["url"].as_str().unwrap(), "not the model");
    }
    tools::set_web(&app, fake.web());
    let id = entry["id"].clone();
    let error = app
        .invoke(channels::MODEL_MANAGER_INSTALL, id.clone())
        .unwrap_err();
    assert!(error.contains("damaged or was modified"), "{error}");
    assert_eq!(names(&fallback), Vec::<String>::new());
    assert!(!host.events(channels::MODEL_MANAGER_PROGRESS).is_empty());
    assert_eq!(
        app.invoke(channels::MODEL_MANAGER_INSTALL, json!("nope")),
        Err("Unknown catalog model: nope".into())
    );
    // The failure freed the slot, and deleting removes what is there.
    for file in entry["files"].as_array().unwrap() {
        let name = file["filename"].as_str().unwrap();
        std::fs::write(fallback.join(name), "x").unwrap();
    }
    let listed = answer(&app, channels::MODEL_MANAGER_LIST, Value::Null);
    assert_eq!(listed["entries"][0]["installed"], json!(true));
    host.clear();
    let listed = answer(&app, channels::MODEL_MANAGER_DELETE, id);
    assert_eq!(listed["entries"][0]["installed"], json!(false));
    assert_eq!(host.events(channels::CUSTOM_MODEL_FILES_LIST), [json!([])]);
}

#[test]
fn custom_folders_and_dialogs() {
    let folder = TempFolder::new("tools-dialogs");
    let (app, host) = testing::app(folder.path());
    let models = folder.path().join("models");
    let other = folder.path().join("other");
    std::fs::create_dir_all(&models).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    let choose = |path: &PathBuf| {
        host.answer_pick(vec![path.clone()]);
        answer(&app, channels::SELECT_CUSTOM_MODEL_FOLDER, Value::Null)
    };
    assert_eq!(choose(&other), Value::Null);
    // Empty: not usable.
    assert_eq!(choose(&models), Value::Null);
    assert_eq!(app.store.custom_models_path(), None);
    for name in ["a.param", "a.bin", "b.pth", "c.onnx", "readme.txt"] {
        std::fs::write(models.join(name), "x").unwrap();
    }
    host.clear();
    assert_eq!(choose(&models), json!(models.to_str()));
    assert_eq!(
        host.events(channels::CUSTOM_MODEL_FILES_LIST),
        [json!(["a", "b.pth", "c.onnx"])]
    );
    assert_eq!(app.store.custom_models_path(), Some(models.clone()));
    host.clear();
    answer(&app, channels::GET_MODELS_LIST, json!(""));
    answer(&app, channels::GET_MODELS_LIST, json!(other.to_str()));
    assert_eq!(host.events(channels::CUSTOM_MODEL_FILES_LIST), [json!([])]);

    let text = other.join("a.exe");
    let picture = other.join("a.JPG");
    host.clear();
    host.answer_pick(vec![text]);
    assert_eq!(
        answer(&app, channels::SELECT_FILE, Value::Null),
        Value::Null
    );
    assert!(host
        .calls()
        .iter()
        .any(|c| matches!(c, Call::Message(title, _) if title == "Invalid File")));
    host.answer_pick(vec![picture.clone()]);
    let chosen = answer(&app, channels::SELECT_FILE, Value::Null);
    assert_eq!(chosen, json!(picture.to_str()));
    assert!(host.calls().contains(&Call::AllowFile(picture)));
    let video = other.join("v.mp4");
    host.answer_pick(vec![video.clone(), other.join("no.png")]);
    let chosen = answer(&app, channels::SELECT_VIDEOS, Value::Null);
    assert_eq!(chosen, json!([video.to_str()]));
    assert_eq!(
        answer(&app, channels::SELECT_VIDEOS, Value::Null),
        json!([])
    );
}

#[test]
fn a_pasted_image_stays_in_the_output_folder_and_replaces_nothing() {
    let folder = TempFolder::new("tools-paste");
    let (app, host) = testing::app(folder.path());
    let out = folder.path().join("out");
    std::fs::create_dir(&out).unwrap();
    std::fs::write(out.join("a.png"), "old").unwrap();
    // `invoke` runs a command to its end.
    let send = |name: &str| {
        host.clear();
        let payload = json!({"name": name, "path": out.to_str(), "encodedBuffer": "bmV3"});
        app.invoke(channels::PASTE_IMAGE, payload).unwrap();
        paste_result(&host)
    };
    assert_eq!(
        send("..\\..\\a.png"),
        (true, out.join("a-2.png").to_str().unwrap().into())
    );
    assert_eq!(std::fs::read(out.join("a.png")).unwrap(), b"old");
    assert_eq!(std::fs::read(out.join("a-2.png")).unwrap(), b"new");
    assert_eq!(
        send("../evil.bat"),
        (false, "Unsupported Image Format".into())
    );
    assert_eq!(
        send("x.exe:y.png"),
        (true, out.join("x.exe_y.png").to_str().unwrap().into())
    );
}

fn paste_result(host: &RecordingHost) -> (bool, String) {
    let ok = host.events(channels::PASTE_IMAGE_SAVE_SUCCESS);
    let failed = host.events(channels::PASTE_IMAGE_SAVE_ERROR);
    let first = |list: &[Value]| list.first().and_then(Value::as_str).map(str::to_string);
    match first(&ok) {
        Some(path) => (true, path),
        None => (false, first(&failed).unwrap()),
    }
}

/// An app whose program is in a folder of the test.
fn installed_app(root: &Path) -> (Arc<App>, PathBuf) {
    let install = root.join("App Dir");
    std::fs::create_dir_all(&install).unwrap();
    let mut paths = testing::paths(root);
    paths.exe = install.join("Upscayl-Next.exe");
    let host = Arc::new(RecordingHost::default());
    (App::new(host, paths), install)
}

#[test]
fn the_explorer_menu_is_added_and_removed_with_the_same_keys() {
    let added = tools::registry_file(Some(("C:\\App Dir\\a.exe", "高画質化")));
    assert!(added.contains(r#"@="\"C:\\App Dir\\a.exe\" \"%1\"""#));
    let removed = tools::registry_file(None);
    let keys = |text: &str| -> Vec<String> {
        let lines = text
            .lines()
            .filter(|l| l.starts_with("[-HKEY_CURRENT_USER"));
        lines.map(str::to_string).collect()
    };
    assert_eq!(keys(&added), keys(&removed));
    assert_eq!(tools::keys().len(), 18);
    assert!(tools::keys()[0].ends_with("\\SystemFileAssociations\\.png\\shell\\UpscaylNext"));

    // The same lines as the uninstaller of version 2 and its TypeScript.
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../common/explorer-menu.ts");
    let source = std::fs::read_to_string(source).unwrap();
    for line in tools::UNINSTALL_CLEANUP {
        let plain = line.replace("UpscaylNext", "${EXPLORER_MENU_KEY}");
        let escaped = plain.replace('\\', "\\\\");
        assert!(source.contains(&escaped), "{line}");
    }
    let old = "a\r\n# This script lies inside the folder\r\n";
    let new = tools::upgrade_uninstaller(old).unwrap();
    assert!(new.contains(&tools::UNINSTALL_CLEANUP.join("\r\n")));
    assert_eq!(tools::upgrade_uninstaller(&new), None);
}

#[test]
fn the_explorer_menu_is_only_written_when_wanted() {
    let folder = TempFolder::new("tools-explorer");
    let (app, install) = installed_app(folder.path());
    let calls = Mutex::new(Vec::new());
    let reg = |args: &[String]| {
        let content = (args[0] == "import").then(|| {
            let bytes = std::fs::read(&args[1]).unwrap();
            assert_eq!(&bytes[..2], [0xff, 0xfe]);
            let units: Vec<u16> = bytes[2..]
                .chunks(2)
                .map(|p| u16::from_le_bytes([p[0], p[1]]))
                .collect();
            String::from_utf16(&units).unwrap()
        });
        calls.lock().unwrap().push((args[0].clone(), content));
        Ok(())
    };
    let sync = |enabled| {
        calls.lock().unwrap().clear();
        let status = tools::sync(&app, "Upscale", enabled, true, &reg).unwrap();
        (status.enabled, calls.lock().unwrap().clone())
    };
    // A portable copy leaves no traces.
    assert_eq!(sync(None), (false, vec![]));
    // The uninstaller of the new Setup counts as installed.
    std::fs::write(install.join("uninstall.exe"), "").unwrap();
    let (enabled, made) = sync(None);
    assert!(enabled && made.len() == 1 && made[0].0 == "import");
    assert!(made[0].1.as_ref().unwrap().contains("@=\"Upscale\""));
    // Up to date: only asked whether it is still there.
    assert_eq!(sync(None).1, [("query".to_string(), None)]);
    let (enabled, made) = sync(Some(false));
    assert!(!enabled && !made[0].1.as_ref().unwrap().contains("@="));
    assert_eq!(app.store.get("explorer-menu-written"), None);
    let failing = |_: &[String]| Err("no".to_string());
    assert!(tools::sync(&app, "Upscale", Some(true), true, &failing).is_err());
    assert!(tools::sync(&app, "Upscale", None, true, &failing).is_ok());
    let unsupported = tools::sync(&app, "Upscale", Some(true), false, &failing).unwrap();
    assert!(!unsupported.supported && !unsupported.enabled);
}

fn put_database(data: &Path) -> PathBuf {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/v2-leveldb");
    let folder = data.join("Local Storage").join("leveldb");
    std::fs::create_dir_all(&folder).unwrap();
    for name in names(&source) {
        std::fs::copy(source.join(&name), folder.join(&name)).unwrap();
    }
    folder
}

fn contents(folder: &Path) -> Vec<(String, Vec<u8>)> {
    names(folder)
        .into_iter()
        .map(|name| {
            let bytes = std::fs::read(folder.join(&name)).unwrap();
            (name, bytes)
        })
        .collect()
}

/// The fixture was written by Electron 44: a sorted table with snappy blocks and
/// a log with later changes and deletions.
#[test]
fn the_settings_of_version_2_are_taken_over_once() {
    let folder = TempFolder::new("tools-import");
    let database = put_database(&folder.path().join("data"));
    let before = contents(&database);
    let (app, _) = testing::app(folder.path());
    let ui = answer(&app, channels::UI_SETTINGS_GET, Value::Null);
    let expected = json!({
        "autoUpdate": "false",
        "customModelsPath": "\"D:\\\\モデル\\\\models\"",
        "gpuId": "\"0,1\"",
        "language": "\"ja\"",
        "lensSize": "120",
        "savedOutputPath": "\"C:\\\\Fotos\\\\é\"",
        "theme": "dark",
        "turnOffNotifications": "true",
        "userStats": "{\"totalUpscayls\":3}",
        "zoomAmount": "150",
    });
    assert_eq!(ui, expected);
    assert_eq!(contents(&database), before);
    assert_eq!(app.store.language(), "ja");

    // Not again: the settings of this version win.
    app.store.set_ui(Some("theme"), Some("light")).unwrap();
    let (app, _) = testing::app(folder.path());
    assert_eq!(app.store.ui()["theme"], json!("light"));
}

#[test]
fn a_damaged_database_means_the_defaults() {
    let folder = TempFolder::new("tools-damaged");
    let database = put_database(&folder.path().join("data"));
    std::fs::write(database.join("MANIFEST-000001"), vec![0xa5; 300]).unwrap();
    let (app, host) = testing::app(folder.path());
    assert!(app.store.ui().is_empty());
    assert!(host
        .calls()
        .iter()
        .any(|c| matches!(c, Call::Log(line) if line.contains("version 2"))));
}

/// Version 2 still running leaves files that cannot be read. A later start
/// tries again and adds only what this version does not have yet.
#[test]
fn a_failed_import_is_tried_again_until_it_works() {
    let folder = TempFolder::new("tools-retry");
    let database = put_database(&folder.path().join("data"));
    let manifest = database.join("MANIFEST-000001");
    let good = std::fs::read(&manifest).unwrap();
    std::fs::write(&manifest, vec![0xa5; 300]).unwrap();
    let (app, _) = testing::app(folder.path());
    // What the page writes by itself and what the user then chooses.
    app.store.set_ui(Some("theme"), Some("light")).unwrap();
    let (app, _) = testing::app(folder.path());
    assert_eq!(app.store.ui().len(), 1);

    std::fs::write(&manifest, &good).unwrap();
    let (app, _) = testing::app(folder.path());
    let ui = app.store.ui();
    assert_eq!(ui["theme"], json!("light"));
    assert_eq!(ui["language"], json!("\"ja\""));

    // Done: what the user removes does not come back.
    app.store.set_ui(Some("language"), None).unwrap();
    let (app, _) = testing::app(folder.path());
    assert!(!app.store.ui().contains_key("language"));
}

#[test]
fn a_reset_of_the_settings_ends_the_import() {
    let folder = TempFolder::new("tools-retry-reset");
    let database = put_database(&folder.path().join("data"));
    let manifest = database.join("MANIFEST-000001");
    let good = std::fs::read(&manifest).unwrap();
    std::fs::write(&manifest, vec![0xa5; 300]).unwrap();
    let (app, _) = testing::app(folder.path());
    app.store.set_ui(None, None).unwrap();
    std::fs::write(&manifest, &good).unwrap();
    let (app, _) = testing::app(folder.path());
    assert!(app.store.ui().is_empty());
}

#[test]
fn the_version_is_told() {
    let folder = TempFolder::new("tools-version");
    let (app, _) = testing::app(folder.path());
    let version = answer(&app, "get-app-version", Value::Null);
    assert!(version.as_str().unwrap().ends_with(" (Orion) FOSS"));
}
