//! Models, the model manager, the job queue and the other tools of the app.
//!
//! Add files below this folder and list their channels here.

use crate::dispatch::Handler;

pub fn handlers() -> Vec<(&'static str, Handler)> {
    Vec::new()
}
