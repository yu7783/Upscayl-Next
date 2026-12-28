//! Models, the model manager, the job queue and the other tools of the app.
//!
//! Add files below this folder and list their channels here.
//!
//! # For the shell
//!
//! Call [`page_loaded`] once the page is there: it removes what an update from
//! version 2 left behind and looks for a newer version.

mod cleanup;
mod dialogs;
pub mod download;
mod explorer;
mod import;
mod models;
mod queue;
mod script;
mod update;
mod windows;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use serde_json::Value;

use crate::dispatch::Handler;
use crate::{App, Paths};

pub use cleanup::cleanup;
pub use explorer::{keys, registry_file, sync, upgrade_uninstaller, Reg, UNINSTALL_CLEANUP};
pub(crate) use import::first_start;
pub use import::read_v2;
pub use models::{list_models, set_web, CATALOG};
pub use script::{launcher_args, update_script, UpdateScript};
pub use update::{
    check, find_checksum, install_kind, merge_file_lists, newer, InstallKind, Updater,
};

/// Installed from a package of version 3, not run from the source tree.
fn is_packaged(paths: &Paths) -> bool {
    ["upn-manifest.txt", "app.asar"]
        .iter()
        .any(|name| paths.resources.join(name).is_file())
}

#[derive(Default)]
struct Loaded(AtomicBool);

/// The work of a start that must not delay the window. Once per run, and only
/// for an installed app.
pub fn page_loaded(app: &Arc<App>) {
    if app.state::<Loaded>().0.swap(true, Ordering::SeqCst) || !is_packaged(&app.paths) {
        return;
    }
    let app = app.clone();
    let spawned = std::thread::Builder::new()
        .name("start-up".into())
        .spawn(move || {
            let updater = Updater::real(&app);
            let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
            cleanup(&app, &updater.install, updater.registered, local.as_deref());
            // Being offline is normal and must not disturb the user.
            if let Err(error) = check(&app, &updater) {
                app.log(&format!("⚠️ Update failed: {error}"));
            }
        });
    drop(spawned);
}

fn app_version(_: &Arc<App>, _: Value) -> Result<Value, String> {
    Ok(format!("{} (Sirius) FOSS", env!("CARGO_PKG_VERSION")).into())
}

pub fn handlers() -> Vec<(&'static str, Handler)> {
    let mut handlers = dialogs::handlers();
    handlers.extend(models::handlers());
    handlers.extend(explorer::handlers());
    handlers.extend(queue::handlers());
    handlers.push(("get-app-version", Handler::Invoke(app_version)));
    handlers
}
