//! Small wrappers over COM and Win32 that need `unsafe`: each says why it is sound.

use std::ffi::c_void;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize, SAFEARRAY};
use windows::Win32::System::Ole::{SafeArrayAccessData, SafeArrayDestroy, SafeArrayGetLBound, SafeArrayGetUBound, SafeArrayUnaccessData};
use windows::Win32::UI::WindowsAndMessaging::{SMTO_ABORTIFHUNG, SMTO_BLOCK, SendMessageTimeoutW};
use windows::core::BSTR;

/// COM is started on this thread in the multithreaded apartment for as long as the guard lives.
pub struct ComGuard(bool, std::marker::PhantomData<*const ()>);

impl ComGuard {
    /// Starts COM in the MTA. A thread that already has another apartment keeps it (`RPC_E_CHANGED_MODE`): the guard then does not end it.
    pub fn mta() -> ComGuard {
        // SAFETY: CoInitializeEx takes no pointers here; each success is paired with CoUninitialize in Drop on the same thread.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        ComGuard(hr.is_ok(), std::marker::PhantomData)
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: paired with the successful CoInitializeEx of `mta`, on the same thread (the guard is not Send).
            unsafe { CoUninitialize() };
        }
    }
}

/// The doubles of a one-dimensional SAFEARRAY (UI Automation's bounding rectangles); the array is destroyed. Empty for a null array.
pub fn take_f64_array(sa: *mut SAFEARRAY) -> Vec<f64> {
    if sa.is_null() {
        return Vec::new();
    }
    let mut out = Vec::new();
    // SAFETY: `sa` is a SAFEARRAY that UI Automation gave us and we own (it is destroyed below, once); the calls only read its bounds and
    // its data while it is locked by SafeArrayAccessData; elements are read inside the bounds, as f64 (VT_R8 arrays).
    unsafe {
        if let (Ok(lo), Ok(hi)) = (SafeArrayGetLBound(sa, 1), SafeArrayGetUBound(sa, 1)) {
            let n = (hi - lo + 1).max(0) as usize;
            let mut data: *mut c_void = std::ptr::null_mut();
            if n > 0 && SafeArrayAccessData(sa, &mut data).is_ok() && !data.is_null() {
                out.extend_from_slice(std::slice::from_raw_parts(data as *const f64, n));
                let _ = SafeArrayUnaccessData(sa);
            }
        }
        let _ = SafeArrayDestroy(sa);
    }
    out
}

/// The integers of a one-dimensional SAFEARRAY of VT_I4 (a runtime id); the array is destroyed.
pub fn take_i32_array(sa: *mut SAFEARRAY) -> Vec<i32> {
    if sa.is_null() {
        return Vec::new();
    }
    let mut out = Vec::new();
    // SAFETY: as in `take_f64_array`, with 4-byte elements.
    unsafe {
        if let (Ok(lo), Ok(hi)) = (SafeArrayGetLBound(sa, 1), SafeArrayGetUBound(sa, 1)) {
            let n = (hi - lo + 1).max(0) as usize;
            let mut data: *mut c_void = std::ptr::null_mut();
            if n > 0 && SafeArrayAccessData(sa, &mut data).is_ok() && !data.is_null() {
                out.extend_from_slice(std::slice::from_raw_parts(data as *const i32, n));
                let _ = SafeArrayUnaccessData(sa);
            }
        }
        let _ = SafeArrayDestroy(sa);
    }
    out
}

/// A BSTR's UTF-16 units (no copy of the allocation, no text kept beyond the vector).
pub fn bstr_units(b: &BSTR) -> Vec<u16> {
    b.to_vec()
}

/// `SendMessageTimeoutW` that cannot hang us: aborts for a hung program, at most `ms`. `None` when it did not answer.
///
/// # Safety
/// `wparam` and `lparam` must be what the message `msg` takes: plain integers, or pointers to buffers that stay alive and are large
/// enough for the message, and that stay alive (are leaked) when this returns `None`, since a program that did not answer in time may
/// still read or write them.
pub unsafe fn send_timeout(hwnd: HWND, msg: u32, wparam: usize, lparam: isize, ms: u32) -> Option<usize> {
    let mut result = 0usize;
    // SAFETY: plain message send; the arguments are as the caller promised.
    let r = unsafe { SendMessageTimeoutW(hwnd, msg, WPARAM(wparam), LPARAM(lparam), SMTO_ABORTIFHUNG | SMTO_BLOCK, ms, Some(&mut result)) };
    (r.0 != 0).then_some(result)
}

/// [`send_timeout`] for a message whose arguments are plain integers.
pub fn send_plain(hwnd: HWND, msg: u32, wparam: usize, lparam: isize, ms: u32) -> Option<usize> {
    // SAFETY: the arguments are integers by the caller's choice of message (no pointers).
    unsafe { send_timeout(hwnd, msg, wparam, lparam, ms) }
}

/// An HRESULT as the text of its hex digits, for facts.
pub fn hr(e: &windows::core::Error) -> String {
    format!("0x{:08X}", e.code().0 as u32)
}

/// Wide, NUL-terminated.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}
