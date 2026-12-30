//! Keeps the computer from going to sleep on its own while a job runs. The
//! screen may still turn off, and the user can still put it to sleep.

/// Until it is dropped.
#[cfg(windows)]
pub(crate) struct Awake(windows_sys::Win32::Foundation::HANDLE);

// SAFETY: a handle of a power request may be used and closed by any thread.
#[cfg(windows)]
unsafe impl Send for Awake {}

#[cfg(windows)]
impl Awake {
    /// None when Windows refuses; the job runs all the same.
    pub(crate) fn new() -> Option<Awake> {
        use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
        use windows_sys::Win32::System::Power::{
            PowerCreateRequest, PowerRequestSystemRequired, PowerSetRequest,
        };
        use windows_sys::Win32::System::Threading::{
            POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0,
        };

        // Shown by `powercfg /requests`.
        let mut reason: Vec<u16> = "Upscayl-Next is working\0".encode_utf16().collect();
        let context = REASON_CONTEXT {
            Version: 0,
            Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
            Reason: REASON_CONTEXT_0 {
                SimpleReasonString: reason.as_mut_ptr(),
            },
        };
        // SAFETY: the context and its text outlive the call, which copies them.
        let handle = unsafe { PowerCreateRequest(&context) };
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            return None;
        }
        let awake = Awake(handle);
        // SAFETY: the handle was just made and is open.
        let set = unsafe { PowerSetRequest(handle, PowerRequestSystemRequired) };
        (set != 0).then_some(awake)
    }
}

#[cfg(windows)]
impl Drop for Awake {
    fn drop(&mut self) {
        // SAFETY: the handle is open and closed only here. Closing it ends the
        // request too.
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
    }
}

/// Version 3 is for Windows; elsewhere this does nothing.
#[cfg(not(windows))]
pub(crate) struct Awake;

#[cfg(not(windows))]
impl Awake {
    pub(crate) fn new() -> Option<Awake> {
        Some(Awake)
    }
}
