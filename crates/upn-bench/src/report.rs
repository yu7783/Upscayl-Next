//! The result file and what happens when a piece of work fails. After a failure
//! of the GPU nothing more is sent to it: a driver that was just reset is easily
//! reset again, and that can freeze the whole PC.

use std::fmt;
use std::io::Write;
use std::path::PathBuf;

use serde_json::{json, Map, Value};

use crate::baseline::Crashed;

pub type Failure = Box<dyn std::error::Error>;

/// The measurement ended early. Why has already been saved and printed.
#[derive(Debug)]
pub struct Halted;

impl fmt::Display for Halted {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "the measurement was stopped")
    }
}

impl std::error::Error for Halted {}

/// The results so far. Saved after every step: a crash of the driver must not
/// lose what has been measured.
pub struct Report {
    values: Map<String, Value>,
    pub file: PathBuf,
}

impl Report {
    pub fn new() -> Result<Report, Failure> {
        const NAME: &str = "upn-bench-result.json";
        let report = Report::at(std::env::current_exe()?.with_file_name(NAME));
        // The folder of the program can be read-only.
        Ok(match report.save() {
            Ok(()) => report,
            Err(_) => Report::at(std::env::temp_dir().join(NAME)),
        })
    }

    fn at(file: PathBuf) -> Report {
        Report {
            values: Map::new(),
            file,
        }
    }

    pub fn add(&mut self, key: &str, value: Value) -> Result<(), Failure> {
        self.values.insert(key.into(), value);
        self.save()
    }

    /// Replaces the file as a whole: a PC that freezes while writing leaves
    /// the previous results.
    fn save(&self) -> Result<(), Failure> {
        let text = serde_json::to_string_pretty(&self.values)?;
        let new = self.file.with_extension("json.tmp");
        let mut file = std::fs::File::create(&new)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&new, &self.file)?;
        Ok(())
    }

    fn finish_running(&mut self) -> Result<(), Failure> {
        self.values.remove("running");
        self.save()
    }

    /// Ends the measurement: saves where and why, and tells the user.
    fn stop(&mut self, step: &str, detail: &str, error: &Failure) -> Failure {
        let engine = error
            .downcast_ref::<upn_engine::Error>()
            .and_then(upn_engine::Error::place);
        let kind = kind(error);
        let stopped = json!({
            "step": step,
            "detail": detail,
            "engine": engine,
            "kind": kind,
            "error": error.to_string(),
        });
        self.values.insert("stopped".into(), stopped);
        let saved = self.finish_running();

        eprintln!("\n{}", what_happened(kind));
        let place = [detail, engine.unwrap_or_default()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("、");
        if place.is_empty() {
            eprintln!("場所: {step}");
        } else {
            eprintln!("場所: {step}（{place}）");
        }
        eprintln!("エラー: {error}");
        eprintln!("残りの計測は行いません。");
        match saved {
            Ok(()) => {
                eprintln!("ここまでの結果を保存しました: {}", self.file.display());
                eprintln!("このファイルを送ってください。");
            }
            Err(error) => eprintln!("結果を保存できませんでした: {error}"),
        }
        Box::new(Halted)
    }
}

fn kind(error: &Failure) -> &'static str {
    use upn_engine::Error;
    match error.downcast_ref::<Error>() {
        Some(Error::DeviceLost(_)) => "device_lost",
        Some(Error::Timeout(_)) => "timeout",
        Some(Error::Vulkan(_)) => "vulkan",
        Some(Error::NoVulkan(_)) => "no_vulkan",
        Some(Error::OutOfMemory) => "out_of_memory",
        _ if error.is::<Crashed>() => "process_failed",
        _ => "other",
    }
}

fn what_happened(kind: &str) -> &'static str {
    match kind {
        "device_lost" => "GPUのドライバーがリセットされたため、計測を中止しました。",
        "timeout" => {
            "GPUの処理が時間内に終わらないため、計測を中止しました。\n\
             GPUはまだ動いているかもしれません。PCの動きがおかしいときは再起動してください。"
        }
        "process_failed" => "現行エンジンが異常終了したため、計測を中止しました。",
        _ => "GPUでエラーが起きたため、計測を中止しました。",
    }
}

fn is_gpu_failure(error: &Failure) -> bool {
    error
        .downcast_ref::<upn_engine::Error>()
        .is_some_and(upn_engine::Error::is_gpu_failure)
        || error.is::<Crashed>()
}

/// The piece of work that is running.
pub struct Piece<'a> {
    report: &'a mut Report,
    step: String,
    /// How far the step got, for the report of a failure.
    pub detail: String,
}

impl Piece<'_> {
    /// Saves what is about to run, so that it is known even if the PC freezes.
    pub fn now(&mut self, step: String) {
        self.step = step;
        // A file that cannot be written shows up when the step ends.
        let _ = self.report.add("running", json!(self.step));
    }
}

/// Runs one piece of work. The outer error ends the measurement, the inner one
/// is harmless and only belongs to this piece.
pub fn work<T>(
    report: &mut Report,
    step: impl Into<String>,
    run: impl FnOnce(&mut Piece) -> Result<T, Failure>,
) -> Result<Result<T, Failure>, Failure> {
    let step = step.into();
    report.add("running", json!(step))?;
    let mut piece = Piece {
        report,
        step,
        detail: String::new(),
    };
    match run(&mut piece) {
        Err(error) if is_gpu_failure(&error) => {
            Err(piece.report.stop(&piece.step, &piece.detail, &error))
        }
        result => {
            piece.report.finish_running()?;
            Ok(result)
        }
    }
}

/// Opens the GPU again after a harmless error. Without it nothing can go on.
pub fn reopen<T>(
    report: &mut Report,
    open: impl FnOnce() -> upn_engine::Result<T>,
) -> Result<T, Failure> {
    const STEP: &str = "GPUの開き直し";
    report.add("running", json!(STEP))?;
    match open() {
        Ok(gpu) => {
            report.finish_running()?;
            Ok(gpu)
        }
        Err(error) => Err(report.stop(STEP, "", &error.into())),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use upn_engine::Error;

    use super::*;

    fn report(name: &str) -> Report {
        let file = format!("upn-bench-test-{}-{name}.json", std::process::id());
        Report::at(std::env::temp_dir().join(file))
    }

    fn saved(file: &Path) -> Value {
        serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap()
    }

    /// Two pieces of work, the first one fails. Returns whether the second ran.
    fn two_steps(report: &mut Report, error: Failure) -> (bool, Result<(), Failure>) {
        let mut second = false;
        let run = || -> Result<(), Failure> {
            report.add("first", json!(1))?;
            let _harmless = work(report, "step", |piece| -> Result<(), Failure> {
                piece.detail = "1枚目".into();
                Err(error)
            })?;
            work(report, "next", |_| {
                second = true;
                Ok(())
            })??;
            Ok(())
        };
        let result = run();
        (second, result)
    }

    #[test]
    fn gpu_failures_end_the_measurement() {
        let cases: [(&str, Failure, &str, Value); 4] = [
            (
                "lost",
                Error::DeviceLost("pass 3 of 12".into()).into(),
                "device_lost",
                json!("pass 3 of 12"),
            ),
            (
                "timeout",
                Error::Timeout(String::new()).into(),
                "timeout",
                Value::Null,
            ),
            (
                "vulkan",
                Error::Vulkan(Default::default()).into(),
                "vulkan",
                Value::Null,
            ),
            (
                "crashed",
                Crashed("exit code: 1".into()).into(),
                "process_failed",
                Value::Null,
            ),
        ];
        for (name, error, kind, engine) in cases {
            let mut report = report(name);
            let text = error.to_string();
            let (second, result) = two_steps(&mut report, error);
            assert!(!second, "{name}");
            assert!(result.unwrap_err().is::<Halted>(), "{name}");
            let file = saved(&report.file);
            assert_eq!(
                file["stopped"],
                json!({
                    "step": "step",
                    "detail": "1枚目",
                    "engine": engine,
                    "kind": kind,
                    "error": text,
                })
            );
            assert_eq!(file["first"], 1);
            assert!(file.get("running").is_none());
            std::fs::remove_file(&report.file).unwrap();
        }
    }

    #[test]
    fn harmless_errors_go_on() {
        let mut report = report("memory");
        let (second, result) = two_steps(&mut report, Error::OutOfMemory.into());
        assert!(second);
        result.unwrap();
        let file = saved(&report.file);
        assert!(file.get("stopped").is_none() && file.get("running").is_none());
        std::fs::remove_file(&report.file).unwrap();
    }

    #[test]
    fn running_is_saved_before_the_work() {
        let mut report = report("running");
        let file = report.file.clone();
        work(&mut report, "tuning", |piece| {
            assert_eq!(saved(&file)["running"], "tuning");
            piece.now("tuning: shader 8x8".into());
            assert_eq!(saved(&file)["running"], "tuning: shader 8x8");
            Ok(())
        })
        .unwrap()
        .unwrap();
        assert!(saved(&file).get("running").is_none());
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn failing_to_reopen_ends_the_measurement() {
        let mut report = report("reopen");
        let result = reopen(&mut report, || -> upn_engine::Result<()> {
            Err(Error::OutOfMemory)
        });
        assert!(result.unwrap_err().is::<Halted>());
        assert_eq!(saved(&report.file)["stopped"]["kind"], "out_of_memory");
        std::fs::remove_file(&report.file).unwrap();
    }

    #[test]
    fn the_file_is_replaced_as_a_whole() {
        let mut report = report("replace");
        report
            .add("a", json!("a long value that must not remain"))
            .unwrap();
        report.add("a", json!(1)).unwrap();
        assert_eq!(saved(&report.file), json!({"a": 1}));
        let new = report.file.with_extension("json.tmp");
        assert!(!new.exists());
        // Writing the new file fails: the old one stays.
        std::fs::create_dir_all(&new).unwrap();
        assert!(report.add("a", json!(2)).is_err());
        assert_eq!(saved(&report.file), json!({"a": 1}));
        std::fs::remove_dir(&new).unwrap();
        std::fs::remove_file(&report.file).unwrap();
    }
}
