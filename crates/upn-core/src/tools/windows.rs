//! The two things of the updater that only Windows can do.

use std::path::Path;

/// Whether the uninstall entry that Setup of version 3 writes points here.
#[cfg(windows)]
pub(super) fn registered_folder(folder: &Path) -> bool {
    use windows_sys::Win32::System::Registry::{
        RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6464KEY,
    };
    let key = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Upscayl-Next");
    let name = wide("InstallLocation");
    let mut buffer = [0u16; 1024];
    let mut size = size_of_val(&buffer) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ | RRF_SUBKEY_WOW6464KEY,
            std::ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if status != 0 {
        return false;
    }
    let length = buffer.iter().position(|&c| c == 0).unwrap_or(0);
    let location = String::from_utf16_lossy(&buffer[..length]);
    // Tauri writes it in quotes.
    let location = location.trim_matches('"').trim_end_matches('\\');
    location.eq_ignore_ascii_case(folder.to_string_lossy().trim_end_matches('\\'))
}

#[cfg(windows)]
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Start Setup.exe, which asks for administrator rights, so `CreateProcess`
/// cannot do it. Passive, as an update, and the app is started again.
#[cfg(windows)]
pub(super) fn run_setup(setup: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let file: Vec<u16> = setup.as_os_str().encode_wide().chain([0]).collect();
    let (verb, arguments) = (wide("open"), wide("/P /UPDATE /R"));
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            arguments.as_ptr(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    // Values up to 32 are errors, for example a refused question of Windows.
    if result as usize > 32 {
        Ok(())
    } else {
        Err(format!("Setup could not be started ({})", result as usize))
    }
}

#[cfg(not(windows))]
pub(super) fn registered_folder(_folder: &Path) -> bool {
    false
}

#[cfg(not(windows))]
pub(super) fn run_setup(_setup: &Path) -> Result<(), String> {
    Err("Updates with Setup.exe exist on Windows only.".into())
}
