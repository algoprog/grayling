//! Programs by the folder their program file is in: what the installer's hooks need before they replace or remove Grayling (docs/notes-windows.md).
//!
//! A program that runs cannot be replaced or deleted on Windows, and the engine host (`grayling.exe`) outlives the app by design. So `grayling stop --wait`
//! asks the host to end and waits, and, with `--folder`, ends as a last resort the programs whose program file is in the folder of the one that asks: found by
//! walking the system's list of processes (`CreateToolhelp32Snapshot`), their file by `QueryFullProcessImageNameW`, ended by `TerminateProcess`.
//! Never by a name alone (Hydor may run a copy of its own, in another folder), never the program that asks, never a folder that is only like this one.
//! No shell, no script, no other program is started for it. The same list tells `grayling-desktop --quit` which copy of itself runs.

use std::path::Path;

/// Whether the program file `image` is in `folder` or below it: the folder's name up to a separator (so `C:\Grayling2\a.exe` is not in `C:\Grayling`),
/// and without regard to case or to `/` against `\`, which is how Windows takes names.
pub fn in_folder(image: &Path, folder: &Path) -> bool {
    let norm = |p: &Path| -> String { p.to_string_lossy().replace('/', "\\").trim_start_matches("\\\\?\\").to_lowercase() };
    let (image, folder) = (norm(image), norm(folder));
    let folder = folder.trim_end_matches('\\');
    !folder.is_empty() && image.len() > folder.len() + 1 && image.starts_with(folder) && image.as_bytes()[folder.len()] == b'\\'
}

#[cfg(windows)]
pub use imp::*;

#[cfg(windows)]
#[allow(unsafe_code)]
mod imp {
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcessId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
        QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject,
    };

    /// The program file of a process, when it can be asked (a protected process of another user cannot).
    fn image_of(pid: u32) -> Option<PathBuf> {
        // SAFETY: OpenProcess with a process id; the handle is closed below; QueryFullProcessImageNameW writes at most `len` units into `buf`.
        unsafe {
            let h: HANDLE = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h.is_null() {
                return None;
            }
            let mut buf = vec![0u16; 1024];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) != 0;
            CloseHandle(h);
            ok.then(|| PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])))
        }
    }

    /// Every process but this one, with its program file.
    pub fn others() -> Vec<(u32, PathBuf)> {
        let mut out = Vec::new();
        // SAFETY: the snapshot is walked with a PROCESSENTRY32W whose size is set, and closed.
        unsafe {
            let me = GetCurrentProcessId();
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap == INVALID_HANDLE_VALUE {
                return out;
            }
            let mut e: PROCESSENTRY32W = std::mem::zeroed();
            e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            let mut ok = Process32FirstW(snap, &mut e) != 0;
            while ok {
                if e.th32ProcessID != me
                    && e.th32ProcessID != 0
                    && let Some(img) = image_of(e.th32ProcessID)
                {
                    out.push((e.th32ProcessID, img));
                }
                ok = Process32NextW(snap, &mut e) != 0;
            }
            CloseHandle(snap);
        }
        out
    }

    /// The other processes whose program file is `exe` (a second copy of the same program).
    pub fn others_with_image(exe: &Path) -> Vec<u32> {
        let want = exe.to_string_lossy().replace('/', "\\").to_lowercase();
        others().into_iter().filter(|(_, p)| p.to_string_lossy().replace('/', "\\").to_lowercase() == want).map(|(pid, _)| pid).collect()
    }

    /// The other processes whose program file is in `folder`, but not the ones named in `spare` (file names, any case).
    pub fn others_in_folder(folder: &Path, spare: &[&str]) -> Vec<(u32, PathBuf)> {
        others()
            .into_iter()
            .filter(|(_, p)| super::in_folder(p, folder))
            .filter(|(_, p)| !p.file_name().is_some_and(|n| spare.iter().any(|s| n.to_string_lossy().eq_ignore_ascii_case(s))))
            .collect()
    }

    /// Waits until none of the processes runs, at most `limit`: true when they are all gone.
    pub fn wait_gone(pids: &[u32], limit: Duration) -> bool {
        let t0 = Instant::now();
        for &pid in pids {
            // SAFETY: OpenProcess for waiting; the handle is closed. A process that cannot be opened is gone (or is not ours to wait for).
            unsafe {
                let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
                if h.is_null() {
                    continue;
                }
                let left = limit.saturating_sub(t0.elapsed()).as_millis().min(u128::from(u32::MAX - 1)) as u32;
                let r = WaitForSingleObject(h, left);
                CloseHandle(h);
                if r != WAIT_OBJECT_0 {
                    return false;
                }
            }
        }
        true
    }

    /// Whether the process still runs.
    pub fn alive(pid: u32) -> bool {
        !wait_gone(&[pid], Duration::ZERO)
    }

    /// Ends a process at once. True when it was ended.
    pub fn terminate(pid: u32) -> bool {
        // SAFETY: OpenProcess for ending it; the handle is closed.
        unsafe {
            let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
            if h.is_null() {
                return false;
            }
            let ok = TerminateProcess(h, 1) != 0;
            CloseHandle(h);
            ok
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_in_a_folder_by_its_path_not_by_its_name() {
        let f = Path::new(r"C:\Users\a\AppData\Local\Grayling");
        assert!(in_folder(Path::new(r"C:\Users\a\AppData\Local\Grayling\grayling.exe"), f));
        assert!(in_folder(Path::new(r"c:\users\A\appdata\local\grayling\sub\x.exe"), f), "case does not matter");
        assert!(in_folder(Path::new("C:/Users/a/AppData/Local/Grayling/grayling.exe"), f), "nor / for \\");
        assert!(in_folder(Path::new(r"\\?\C:\Users\a\AppData\Local\Grayling\grayling.exe"), f), "nor the long form");
        assert!(
            in_folder(Path::new(r"C:\Users\a\AppData\Local\Grayling\grayling.exe"), Path::new(r"C:\Users\a\AppData\Local\Grayling\")),
            "nor a last separator"
        );
        assert!(!in_folder(Path::new(r"C:\Users\a\AppData\Local\Grayling2\grayling.exe"), f), "a folder that only starts like it");
        assert!(!in_folder(Path::new(r"C:\Hydor\grayling.exe"), f), "a program of the same name elsewhere");
        assert!(!in_folder(Path::new(r"C:\Users\a\AppData\Local\Grayling"), f), "the folder itself");
        assert!(!in_folder(Path::new(r"C:\x\grayling.exe"), Path::new("")), "no folder says nothing");
    }
}
