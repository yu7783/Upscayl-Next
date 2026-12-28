//! The PowerShell that replaces the files of a folder install after the app has
//! closed. The same text as version 2 wrote.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub struct UpdateScript<'a> {
    pub install_dir: &'a Path,
    pub stage_dir: &'a Path,
    pub backup_dir: &'a Path,
    /// Holds the staged files and the backup. Removed at the end.
    pub work_dir: &'a Path,
    pub exe_name: &'a str,
    pub version: &'a str,
    pub app_pid: u32,
    pub log_path: &'a Path,
    pub wait_seconds: u32,
    /// Start the app again when done.
    pub launch: bool,
    /// Shown when the previous version is started again instead.
    pub failure_message: Option<&'a str>,
}

/// PowerShell also ends a single-quoted string at the typographic quotes.
fn quote(value: &str) -> String {
    let mut quoted = String::from("'");
    for c in value.chars() {
        quoted.push(c);
        if matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201a}' | '\u{201b}') {
            quoted.push(c);
        }
    }
    quoted.push('\'');
    quoted
}

fn quote_path(path: &Path) -> String {
    quote(&path.to_string_lossy())
}

/// Moves the staged files over the installed ones and starts the app again.
/// Every replaced file is kept until the end, so a failure restores the previous
/// version completely.
pub fn update_script(o: &UpdateScript) -> String {
    let template = include_str!("update.ps1");
    let launch = if o.launch {
        "if (Test-Path -LiteralPath $exe) { Start-Process -FilePath $exe -WorkingDirectory $installDir }\n"
    } else {
        ""
    };
    let failure = o.failure_message.map_or(String::new(), |message| {
        format!(
            "if ($failed) {{ [void](New-Object -ComObject WScript.Shell).Popup({}, 0, 'Upscayl-Next', 48) }}\n",
            quote(message)
        )
    });
    let started = o.work_dir.join("started");
    let wait = o.wait_seconds.to_string();
    let pid = o.app_pid.to_string();
    let values = [
        ("installDir", quote_path(o.install_dir)),
        ("stageDir", quote_path(o.stage_dir)),
        ("backupDir", quote_path(o.backup_dir)),
        ("version", quote(o.version)),
        ("logPath", quote_path(o.log_path)),
        ("started", quote_path(&started)),
        ("waitSeconds", wait),
        ("appPid", pid),
        ("exeName", quote(o.exe_name)),
        ("launch", launch.to_string()),
        ("workDir", quote_path(o.work_dir)),
        ("failure", failure),
    ];
    // One pass, so that a value that looks like a placeholder stays as it is.
    let mut script = String::new();
    let mut rest = template.replace("\r\n", "\n");
    while let Some(at) = rest.find("@@") {
        script.push_str(&rest[..at]);
        let after = &rest[at + 2..];
        let end = after.find("@@").unwrap_or(after.len());
        if let Some((_, value)) = values.iter().find(|(name, _)| *name == &after[..end]) {
            script.push_str(value);
        }
        rest = after[(end + 2).min(after.len())..].to_string();
    }
    script.push_str(&rest);
    script.trim_end().replace('\n', "\r\n")
}

/// Arguments for a PowerShell that starts the script in a second one and exits.
pub fn launcher_args(powershell: &Path, script: &Path) -> [String; 3] {
    let arguments = format!(
        "-NoProfile -ExecutionPolicy Bypass -File \"{}\"",
        script.to_string_lossy()
    );
    [
        "-NoProfile".into(),
        "-Command".into(),
        format!(
            "$ErrorActionPreference='Stop'; Start-Process -FilePath {} -WindowStyle Hidden -ArgumentList {}",
            quote_path(powershell),
            quote(&arguments)
        ),
    ]
}

/// Now as "2026-01-31T12:00:00.000Z".
pub(super) fn iso_time() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    iso(now.as_secs(), now.subsec_millis())
}

fn iso(seconds: u64, millis: u32) -> String {
    // Days since 1970 to a date (Howard Hinnant's civil_from_days).
    let z = seconds / 86_400 + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    let time = seconds % 86_400;
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{millis:03}Z",
        time / 3600,
        time / 60 % 60,
        time % 60
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn times_are_written_as_iso() {
        assert_eq!(super::iso(0, 0), "1970-01-01T00:00:00.000Z");
        assert_eq!(super::iso(1_709_251_199, 5), "2024-02-29T23:59:59.005Z");
    }
}
