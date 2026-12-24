//! What the page shows about this computer.

use serde_json::{json, Value};

/// `{platform, release, arch, model, cpuCount, gpu?}`, as version 2 sent it.
pub fn info() -> Value {
    let platform = if cfg!(windows) {
        "win"
    } else if cfg!(target_os = "macos") {
        "mac"
    } else {
        "linux"
    };
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "x86" => "x86",
        "aarch64" => "arm64",
        other => other,
    };
    let (release, model) = os();
    let mut info = json!({
        "platform": platform,
        "release": release,
        "arch": arch,
        "model": model.trim(),
        "cpuCount": std::thread::available_parallelism().map_or(1, usize::from),
    });
    let gpus = crate::gpu::gpus();
    let fastest = upn_engine::gpu::default_gpu(gpus).and_then(|i| gpus.get(i));
    if let Some(gpu) = fastest {
        info["gpu"] = json!({
            "name": gpu.name,
            "vendorId": gpu.vendor_id,
            "deviceId": gpu.device_id,
            "driver": gpu.driver,
            "active": true,
        });
    }
    info
}

/// Release of the system and name of the processor.
#[cfg(windows)]
fn os() -> (String, String) {
    use windows_sys::Win32::System::Registry::{
        RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
    };

    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
    let read = |key: &str, name: &str, kind: u32, into: &mut [u16]| -> bool {
        let mut bytes = size_of_val(into) as u32;
        // SAFETY: null-terminated names and a buffer of the size that is said.
        let status = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                wide(key).as_ptr(),
                wide(name).as_ptr(),
                kind,
                std::ptr::null_mut(),
                into.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        status == 0
    };
    let text = |key: &str, name: &str| {
        let mut buffer = [0u16; 256];
        if !read(key, name, RRF_RT_REG_SZ, &mut buffer) {
            return String::new();
        }
        let length = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
        String::from_utf16_lossy(&buffer[..length])
    };
    let number = |key: &str, name: &str| {
        let mut buffer = [0u16; 2];
        read(key, name, RRF_RT_REG_DWORD, &mut buffer)
            .then(|| u32::from(buffer[0]) | (u32::from(buffer[1]) << 16))
    };
    let version = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    let release = format!(
        "{}.{}.{}",
        number(version, "CurrentMajorVersionNumber").unwrap_or(10),
        number(version, "CurrentMinorVersionNumber").unwrap_or(0),
        text(version, "CurrentBuildNumber"),
    );
    let processor = r"HARDWARE\DESCRIPTION\System\CentralProcessor\0";
    (release, text(processor, "ProcessorNameString"))
}

#[cfg(not(windows))]
fn os() -> (String, String) {
    let release = std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
    let model = std::fs::read_to_string("/proc/cpuinfo")
        .unwrap_or_default()
        .lines()
        .find_map(|line| line.strip_prefix("model name")?.split_once(':'))
        .map(|(_, name)| name.to_string())
        .unwrap_or_default();
    (release.trim().to_string(), model)
}
