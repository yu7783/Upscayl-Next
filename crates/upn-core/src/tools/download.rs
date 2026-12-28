//! Downloads over https that only appear under their name once complete and
//! unchanged (SHA-256), and the one place that talks to the network.

use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{sync_channel, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

const MAX_REDIRECTS: u32 = 5;
const IDLE: Duration = Duration::from_secs(60);
/// Only bounds the reader thread that was given up on.
const LONGEST: Duration = Duration::from_secs(6 * 60 * 60);

/// One answer of a server, redirects not followed.
pub struct Answer {
    pub status: u16,
    pub location: Option<String>,
    /// 0 when the server does not say.
    pub length: u64,
    pub body: Box<dyn Read + Send>,
}

/// A GET request. Tests answer it themselves, so none needs the network.
pub type Web = Arc<dyn Fn(&str) -> Result<Answer, String> + Send + Sync>;

/// The real network, with the certificates and proxy variables of the system.
pub fn web() -> Web {
    Arc::new(|url| {
        let tls = ureq::tls::TlsConfig::builder()
            .root_certs(ureq::tls::RootCerts::PlatformVerifier)
            .build();
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            .user_agent("Upscayl-Next")
            .tls_config(tls)
            .timeout_connect(Some(IDLE))
            .timeout_recv_response(Some(IDLE))
            .timeout_recv_body(Some(LONGEST))
            .build()
            .into();
        let response = agent.get(url).call().map_err(|error| error.to_string())?;
        let header = |name: &str| {
            response
                .headers()
                .get(name)
                .and_then(|value| value.to_str().ok())
                .map(str::to_string)
        };
        Ok(Answer {
            status: response.status().as_u16(),
            location: header("location"),
            length: header("content-length")
                .and_then(|text| text.parse().ok())
                .unwrap_or(0),
            body: Box::new(response.into_body().into_reader()),
        })
    })
}

/// A redirect target, which may be relative to the address that sent it.
fn join(base: &str, location: &str) -> String {
    if location.contains("://") {
        return location.to_string();
    }
    if let Some(rest) = location.strip_prefix("//") {
        return format!("https://{rest}");
    }
    let path = base.split(['?', '#']).next().unwrap_or(base);
    let host_start = path.find("://").map_or(0, |at| at + 3);
    let host_end = path[host_start..]
        .find('/')
        .map_or(path.len(), |at| host_start + at);
    if location.starts_with('/') {
        return format!("{}{location}", &path[..host_end]);
    }
    let folder = path.rfind('/').filter(|&at| at >= host_end);
    format!("{}/{location}", &path[..folder.unwrap_or(host_end)])
}

/// The answer with status 200. Every address on the way must be https.
pub fn open(web: &Web, url: &str) -> Result<Answer, String> {
    let mut url = url.to_string();
    for redirects in 0.. {
        if !url.starts_with("https://") {
            return Err(format!("Refusing to download over an insecure link: {url}"));
        }
        let answer = web(&url)?;
        match (answer.status, &answer.location) {
            (200, _) => return Ok(answer),
            (300..=399, Some(location)) if redirects < MAX_REDIRECTS => {
                url = join(&url, location);
            }
            (status, _) => return Err(format!("HTTP {status} while downloading {url}")),
        }
    }
    unreachable!("the loop returns")
}

/// Takes a block and the announced total.
pub(crate) type Sink<'a> = dyn FnMut(&[u8], u64) -> Result<(), String> + 'a;

enum Part {
    Start(u64),
    Data(Vec<u8>),
    End,
    Failed(String),
}

/// Request and read on a thread of their own, so that a silent server and a
/// cancel are noticed while a read blocks. `sink` gets every block and the
/// announced total.
pub(crate) fn receive(
    web: &Web,
    url: &str,
    idle: Duration,
    cancelled: &dyn Fn() -> bool,
    sink: &mut Sink,
) -> Result<(), String> {
    let (sender, parts) = sync_channel(4);
    let (web, address) = (web.clone(), url.to_string());
    std::thread::Builder::new()
        .name("download".into())
        .spawn(move || {
            let mut answer = match open(&web, &address) {
                Ok(answer) => answer,
                Err(error) => return drop(sender.send(Part::Failed(error))),
            };
            if sender.send(Part::Start(answer.length)).is_err() {
                return;
            }
            let mut buffer = vec![0; 64 * 1024];
            loop {
                let part = match answer.body.read(&mut buffer) {
                    Ok(0) => Part::End,
                    Ok(read) => Part::Data(buffer[..read].to_vec()),
                    Err(error) => Part::Failed(error.to_string()),
                };
                let more = matches!(part, Part::Data(_));
                // Fails when the receiver gave up.
                if sender.send(part).is_err() || !more {
                    return;
                }
            }
        })
        .map_err(|error| error.to_string())?;
    let mut total = 0;
    let mut heard = Instant::now();
    loop {
        if cancelled() {
            return Err("The download was aborted.".into());
        }
        let part = parts.recv_timeout(Duration::from_millis(100).min(idle));
        match part {
            Ok(Part::Start(length)) => total = length,
            Ok(Part::Data(data)) => sink(&data, total)?,
            Ok(Part::End) => return Ok(()),
            Ok(Part::Failed(error)) => return Err(error),
            Err(RecvTimeoutError::Timeout) if heard.elapsed() < idle => continue,
            Err(RecvTimeoutError::Timeout) => return Err(format!("Timed out downloading {url}")),
            Err(RecvTimeoutError::Disconnected) => {
                return Err(format!("The download broke off: {url}"))
            }
        }
        heard = Instant::now();
    }
}

fn temporary(dest: &Path) -> PathBuf {
    let mut name = dest.as_os_str().to_os_string();
    name.push(".download.tmp");
    name.into()
}

/// The hash of a file as lowercase hex.
pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// `download_file` with a given network.
pub fn download_from(
    web: &Web,
    url: &str,
    dest: &Path,
    sha256: &str,
    progress: &mut dyn FnMut(u64, u64),
    cancelled: &dyn Fn() -> bool,
) -> Result<(), String> {
    let part = temporary(dest);
    let result = (|| {
        let failed = |error: std::io::Error| format!("{error}: {}", dest.display());
        let mut file = None;
        let mut hash = Sha256::new();
        let mut done = 0;
        receive(web, url, IDLE, cancelled, &mut |data, total| {
            // Made only now: a refused address leaves nothing behind.
            if file.is_none() {
                file = Some(File::create(&part).map_err(failed)?);
            }
            if let Some(file) = &mut file {
                file.write_all(data).map_err(failed)?;
            }
            hash.update(data);
            done += data.len() as u64;
            progress(done, total);
            Ok(())
        })?;
        if hex(&hash.finalize()) != sha256.to_ascii_lowercase() {
            let name = dest.file_name().unwrap_or_default().to_string_lossy();
            return Err(format!(
                "The downloaded file is damaged or was modified: {name}. Please try again."
            ));
        }
        // An empty file never reached the sink.
        let file = match file {
            Some(file) => file,
            None => File::create(&part).map_err(failed)?,
        };
        file.sync_all().map_err(failed)?;
        drop(file);
        crate::output::rename(&part, dest).map_err(failed)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result
}

/// Download `url` to `dest`. https only, at most 5 redirects, given up after 60
/// seconds of silence; `dest` is replaced only by a file with this SHA-256.
pub fn download_file(
    url: &str,
    dest: &Path,
    sha256: &str,
    progress: &mut dyn FnMut(u64, u64),
    cancelled: &dyn Fn() -> bool,
) -> Result<(), String> {
    download_from(&web(), url, dest, sha256, progress, cancelled)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sends one byte and then nothing.
    struct Stalls(bool);

    impl Read for Stalls {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            if std::mem::replace(&mut self.0, true) {
                std::thread::sleep(Duration::from_secs(5));
                return Ok(0);
            }
            buffer[0] = 1;
            Ok(1)
        }
    }

    #[test]
    fn a_silent_server_is_given_up_and_a_cancel_does_not_wait() {
        let web: Web = Arc::new(|_| {
            Ok(Answer {
                status: 200,
                location: None,
                length: 2,
                body: Box::new(Stalls(false)),
            })
        });
        let start = Instant::now();
        let idle = Duration::from_millis(300);
        let result = receive(&web, "https://a/x", idle, &|| false, &mut |_, _| Ok(()));
        assert_eq!(result, Err("Timed out downloading https://a/x".into()));
        let got = std::cell::Cell::new(false);
        let result = receive(&web, "https://a/x", IDLE, &|| got.get(), &mut |_, _| {
            got.set(true);
            Ok(())
        });
        assert!(result.unwrap_err().contains("abort"));
        assert!(start.elapsed() < Duration::from_secs(4));
    }

    #[test]
    fn redirects_can_be_relative() {
        let base = "https://host/a/b?x=1";
        assert_eq!(join(base, "https://other/c"), "https://other/c");
        assert_eq!(join(base, "//other/c"), "https://other/c");
        assert_eq!(join(base, "/c"), "https://host/c");
        assert_eq!(join(base, "c"), "https://host/a/c");
        assert_eq!(join("https://host", "c"), "https://host/c");
    }
}
