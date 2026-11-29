//! Which program a window or a box belongs to, and whether we may read it.

use grayling_app::system::App;
use std::collections::HashMap;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, TRUE};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, OpenProcessToken, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{EnumChildWindows, GetClassNameW, GetWindowThreadProcessId};
use windows::core::{BOOL, PWSTR};

/// An owned process handle.
struct Proc(HANDLE);

impl Proc {
    fn open(pid: u32, access: windows::Win32::System::Threading::PROCESS_ACCESS_RIGHTS) -> Option<Proc> {
        // SAFETY: OpenProcess takes no pointers; the handle is owned by the returned guard and closed once in Drop.
        unsafe { OpenProcess(access, false, pid).ok().filter(|h| !h.is_invalid()).map(Proc) }
    }
}

impl Drop for Proc {
    fn drop(&mut self) {
        // SAFETY: the handle came from OpenProcess and is closed only here.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// The exe's file name without `.exe` ("notepad"), and the full path's last part as it is spelt. `None` when the process cannot be opened.
pub fn exe_name(pid: u32) -> Option<String> {
    let p = Proc::open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    // SAFETY: `buf` is `len` units long and outlives the call; the call writes at most `len` units and sets `len` to how many.
    unsafe { QueryFullProcessImageNameW(p.0, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).ok()? };
    let path = String::from_utf16_lossy(&buf[..len as usize]);
    Some(file_stem(&path))
}

/// "C:\Windows\notepad.exe" is "notepad".
pub fn file_stem(path: &str) -> String {
    let name = path.rsplit(['\\', '/']).next().unwrap_or(path);
    match name.rsplit_once('.') {
        Some((stem, ext)) if ext.eq_ignore_ascii_case("exe") => stem.to_string(),
        _ => name.to_string(),
    }
}

/// Whether the process runs elevated (administrator). `None` when it cannot even be opened. For a process of a higher integrity than
/// ours, opening its token is refused: that counts as elevated (a program we cannot read for that reason).
pub fn is_elevated(pid: u32) -> Option<bool> {
    let p = Proc::open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    let mut tok = HANDLE::default();
    // SAFETY: `tok` is a valid out-pointer; the token handle is closed below.
    unsafe {
        if OpenProcessToken(p.0, TOKEN_QUERY, &mut tok).is_err() {
            return Some(true);
        }
        let mut e = TOKEN_ELEVATION::default();
        let mut got = 0u32;
        let r = GetTokenInformation(
            tok,
            TokenElevation,
            Some(&mut e as *mut _ as *mut _),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut got,
        );
        let _ = CloseHandle(tok);
        r.ok()?;
        Some(e.TokenIsElevated != 0)
    }
}

/// Whether a program cannot be read from here because it is elevated and we are not (UIPI).
pub fn blocked_by_elevation(pid: u32, ours_elevated: bool) -> bool {
    !ours_elevated && pid != 0 && is_elevated(pid).unwrap_or(false)
}

/// Whether this process is elevated.
pub fn ours_elevated() -> bool {
    // SAFETY: GetCurrentProcessId has no arguments.
    is_elevated(unsafe { GetCurrentProcessId() }).unwrap_or(false)
}

fn class_of(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    // SAFETY: the buffer is 128 units and the call writes at most that many.
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

/// The pid that owns a window.
pub fn pid_of_window(hwnd: HWND) -> u32 {
    let mut pid = 0u32;
    // SAFETY: `pid` is a valid out-pointer.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

/// The pid of the real program of a UWP frame: the process of its `Windows.UI.Core.CoreWindow` child (the frame belongs to
/// ApplicationFrameHost).
fn core_window_pid(frame: HWND) -> Option<u32> {
    struct Found(Option<u32>);
    unsafe extern "system" fn each(child: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: lparam is the pointer to the `Found` on the stack of `core_window_pid`, alive for the whole enumeration.
        let found = unsafe { &mut *(lparam.0 as *mut Found) };
        if class_of(child) == "Windows.UI.Core.CoreWindow" {
            found.0 = Some(pid_of_window(child));
            return BOOL(0);
        }
        TRUE
    }
    let mut f = Found(None);
    // SAFETY: `each` matches WNDENUMPROC, and `f` outlives the synchronous enumeration.
    unsafe {
        let _ = EnumChildWindows(Some(frame), Some(each), LPARAM(&mut f as *mut Found as isize));
    }
    f.0.filter(|p| *p != 0)
}

/// What is known of programs, so that each is looked up once (a pid and the window it was for).
#[derive(Default)]
pub struct AppCache {
    map: HashMap<(u32, isize), App>,
}

impl AppCache {
    /// The program of the process `pid`; when it is ApplicationFrameHost, that of the CoreWindow child of `top` (the top window).
    pub fn app(&mut self, pid: u32, top: Option<HWND>) -> App {
        let key = (pid, top.map_or(0, |h| h.0 as isize));
        if let Some(a) = self.map.get(&key) {
            return a.clone();
        }
        let mut real = pid;
        let mut exe = exe_name(pid);
        if exe.as_deref().is_some_and(|e| e.eq_ignore_ascii_case("ApplicationFrameHost"))
            && let Some(p) = top.and_then(core_window_pid)
        {
            real = p;
            exe = exe_name(p).or(exe);
        }
        let name = exe.clone().unwrap_or_default();
        let app = App { pid: real, bundle: None, exe, name, wm_class: None };
        if self.map.len() > 64 {
            self.map.clear();
        }
        self.map.insert(key, app.clone());
        app
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exe_names() {
        assert_eq!(file_stem(r"C:\Windows\System32\notepad.exe"), "notepad");
        assert_eq!(file_stem(r"C:\x\MSEDGE.EXE"), "MSEDGE");
        assert_eq!(file_stem("code"), "code");
        assert_eq!(file_stem(r"C:\x\a.b.exe"), "a.b");
    }
}
