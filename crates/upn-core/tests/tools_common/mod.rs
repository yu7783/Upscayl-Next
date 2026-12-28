//! A network that answers from a list, so that no test needs the real one.

#![allow(dead_code)] // Each test file uses a part.

use std::collections::HashMap;
use std::io::Cursor;
use std::sync::{Arc, Mutex};

use sha2::{Digest, Sha256};
use upn_core::tools::download::{Answer, Web};

/// Status, redirect target and body.
type Page = (u16, Option<String>, Vec<u8>);

#[derive(Default)]
pub struct Fake {
    pages: Mutex<HashMap<String, Page>>,
    pub asked: Mutex<Vec<String>>,
}

impl Fake {
    pub fn new() -> Arc<Fake> {
        Arc::default()
    }

    pub fn file(&self, url: &str, body: impl Into<Vec<u8>>) {
        let page = (200, None, body.into());
        self.pages.lock().unwrap().insert(url.into(), page);
    }

    pub fn redirect(&self, url: &str, to: &str) {
        let page = (302, Some(to.to_string()), Vec::new());
        self.pages.lock().unwrap().insert(url.into(), page);
    }

    pub fn web(self: &Arc<Self>) -> Web {
        let fake = self.clone();
        Arc::new(move |url| {
            fake.asked.lock().unwrap().push(url.into());
            let pages = fake.pages.lock().unwrap();
            let (status, location, body) =
                pages.get(url).cloned().unwrap_or((404, None, Vec::new()));
            Ok(Answer {
                status,
                location,
                length: body.len() as u64,
                body: Box::new(Cursor::new(body)),
            })
        })
    }
}

pub fn sha256(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
