//! The few direct calls to Windows.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::ptr::{null, null_mut};

use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
use windows_sys::Win32::System::LibraryLoader::{LoadLibraryExW, LOAD_WITH_ALTERED_SEARCH_PATH};
use windows_sys::Win32::System::SystemInformation::{GetLocalTime, GetSystemDirectoryW};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, IDOK, MB_ICONERROR, MB_OKCANCEL, SW_SHOWNORMAL,
};

const WEBVIEW2_DOWNLOAD: &str = "https://go.microsoft.com/fwlink/p/?LinkId=2124703";

fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

/// A `vulkan-1.dll` next to the program (version 2 shipped one with Electron)
/// would be loaded instead of the driver's. Loading the system one first makes
/// every later load by name find it.
pub fn load_vulkan_from_system() {
    let mut folder = [0u16; 260];
    // SAFETY: the buffer is as long as said.
    let length = unsafe { GetSystemDirectoryW(folder.as_mut_ptr(), folder.len() as u32) } as usize;
    if length == 0 || length >= folder.len() {
        return;
    }
    let mut path = folder[..length].to_vec();
    path.extend(wide(r"\vulkan-1.dll"));
    // SAFETY: a null-terminated path. A PC without Vulkan just gets null.
    unsafe { LoadLibraryExW(path.as_ptr(), null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH) };
}

/// A program of the window kind has no console of its own.
pub fn attach_to_parent_console() {
    // SAFETY: no pointers; it fails harmlessly without a parent console.
    unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}

/// Without the WebView2 runtime there is no window to say so in.
pub fn webview_is_installed() -> bool {
    if tauri::webview_version().is_ok() {
        return true;
    }
    let text = wide(
        "Upscayl-Next を動かすには Microsoft Edge WebView2 ランタイムが必要です。\n\
         「OK」を押すとダウンロードページを開きます。\n\n\
         Upscayl-Next needs the Microsoft Edge WebView2 Runtime.\n\
         Press OK to open the download page.",
    );
    let title = wide("Upscayl-Next");
    // SAFETY: null-terminated strings that outlive the calls.
    unsafe {
        let flags = MB_OKCANCEL | MB_ICONERROR;
        if MessageBoxW(null_mut(), text.as_ptr(), title.as_ptr(), flags) == IDOK {
            let (open, url) = (wide("open"), wide(WEBVIEW2_DOWNLOAD));
            ShellExecuteW(
                null_mut(),
                open.as_ptr(),
                url.as_ptr(),
                null(),
                null(),
                SW_SHOWNORMAL,
            );
        }
    }
    false
}

pub fn local_time() -> String {
    // SAFETY: a plain structure of numbers that the call fills.
    let time = unsafe {
        let mut time = std::mem::zeroed();
        GetLocalTime(&mut time);
        time
    };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
        time.wYear,
        time.wMonth,
        time.wDay,
        time.wHour,
        time.wMinute,
        time.wSecond,
        time.wMilliseconds
    )
}
