//! Free and total memory (what the limits of service.ts are checked against), and this program's own.
//!
//! Linux: `MemAvailable` of /proc/meminfo. macOS: `vm_stat` as Activity Monitor counts it (free pages and those the system gives
//! back at once: inactive, speculative, purgeable), as Hydor's server/models/machine.ts does. Windows: GlobalMemoryStatusEx.

/// Where the host asks how much memory there is (a trait, so that tests choose).
pub trait MemoryProbe: Send + Sync {
    /// What the system could give a new program now, in bytes; None when it cannot be told.
    fn available(&self) -> Option<u64>;
    /// The computer's memory, in bytes.
    fn total(&self) -> Option<u64>;
}

pub struct System;

impl MemoryProbe for System {
    fn available(&self) -> Option<u64> {
        available()
    }
    fn total(&self) -> Option<u64> {
        total()
    }
}

/// `(MemTotal, MemAvailable)` of /proc/meminfo, in bytes.
pub fn parse_meminfo(s: &str) -> (Option<u64>, Option<u64>) {
    let get = |key: &str| {
        s.lines().find_map(|l| {
            let rest = l.strip_prefix(key)?.strip_prefix(':')?;
            Some(rest.trim().trim_end_matches("kB").trim().parse::<u64>().ok()? * 1024)
        })
    };
    (get("MemTotal"), get("MemAvailable"))
}

/// Bytes of free memory from `vm_stat`'s output: free, inactive, speculative and purgeable pages.
pub fn parse_vm_stat(out: &str) -> Option<u64> {
    let page =
        out.split("page size of ").nth(1).and_then(|r| r.split_whitespace().next()).and_then(|n| n.parse::<u64>().ok()).unwrap_or(4096);
    let pages = |k: &str| -> u64 {
        out.lines()
            .find_map(|l| {
                let rest = l.trim().strip_prefix(&format!("Pages {k}:"))?;
                rest.trim().trim_end_matches('.').parse::<u64>().ok()
            })
            .unwrap_or(0)
    };
    let n = pages("free") + pages("inactive") + pages("speculative") + pages("purgeable");
    (n > 0).then_some(n * page)
}

#[cfg(target_os = "linux")]
pub fn available() -> Option<u64> {
    parse_meminfo(&std::fs::read_to_string("/proc/meminfo").ok()?).1
}

#[cfg(target_os = "linux")]
pub fn total() -> Option<u64> {
    parse_meminfo(&std::fs::read_to_string("/proc/meminfo").ok()?).0
}

#[cfg(target_os = "macos")]
pub fn available() -> Option<u64> {
    let out = std::process::Command::new("vm_stat").output().ok()?;
    parse_vm_stat(&String::from_utf8_lossy(&out.stdout))
}

#[cfg(target_os = "macos")]
pub fn total() -> Option<u64> {
    let out = std::process::Command::new("sysctl").args(["-n", "hw.memsize"]).output().ok()?;
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

#[cfg(windows)]
fn status() -> Option<windows_sys::Win32::System::SystemInformation::MEMORYSTATUSEX> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    #[allow(unsafe_code)]
    // SAFETY: a zeroed MEMORYSTATUSEX with its length set, as GlobalMemoryStatusEx asks.
    unsafe {
        let mut s: MEMORYSTATUSEX = std::mem::zeroed();
        s.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        (GlobalMemoryStatusEx(&mut s) != 0).then_some(s)
    }
}

#[cfg(windows)]
pub fn available() -> Option<u64> {
    status().map(|s| s.ullAvailPhys)
}

#[cfg(windows)]
pub fn total() -> Option<u64> {
    status().map(|s| s.ullTotalPhys)
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
pub fn available() -> Option<u64> {
    None
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
pub fn total() -> Option<u64> {
    None
}

/// This program's resident memory, in MB (`info`'s `worker_mb`: the small model runs inside it).
pub fn own_rss_mb() -> Option<u64> {
    rss_mb(std::process::id())
}

/// The resident memory of a process, in MB (the program's own, or llama-server's). None when it cannot be told (the process is gone).
pub fn rss_mb(pid: u32) -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let s = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
        let kb: u64 = s.lines().find_map(|l| l.strip_prefix("VmRSS:"))?.trim().trim_end_matches("kB").trim().parse().ok()?;
        Some(kb / 1024)
    }
    #[cfg(target_os = "macos")]
    {
        let out = std::process::Command::new("ps").args(["-o", "rss=", "-p", &pid.to_string()]).output().ok()?;
        Some(String::from_utf8_lossy(&out.stdout).trim().parse::<u64>().ok()? / 1024)
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
        use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ};
        #[allow(unsafe_code)]
        // SAFETY: a handle opened for reading the counters and closed again; a zeroed counters struct with its size set.
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, 0, pid);
            if h.is_null() {
                return None;
            }
            let mut c: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
            c.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
            let ok = GetProcessMemoryInfo(h, &mut c, c.cb) != 0;
            CloseHandle(h);
            ok.then_some(c.WorkingSetSize as u64 / (1024 * 1024))
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = pid;
        None
    }
}

/// Linux: a process's resident memory in MB, as (anonymous, file-backed): the models mapped from files cost the second kind, which the
/// system gives back when it needs the room.
pub fn rss_parts_mb(pid: u32) -> Option<(u64, u64)> {
    #[cfg(target_os = "linux")]
    {
        let s = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
        let kb =
            |key: &str| -> Option<u64> { s.lines().find_map(|l| l.strip_prefix(key))?.trim().trim_end_matches("kB").trim().parse().ok() };
        Some((kb("RssAnon:")? / 1024, kb("RssFile:")? / 1024))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = pid;
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meminfo() {
        let s = "MemTotal:       32768000 kB\nMemFree:         1000 kB\nMemAvailable:   16384000 kB\nBuffers: 5 kB\n";
        assert_eq!(parse_meminfo(s), (Some(32_768_000 * 1024), Some(16_384_000 * 1024)));
        assert_eq!(parse_meminfo("nothing"), (None, None));
    }

    #[test]
    fn vm_stat() {
        let out = "Mach Virtual Memory Statistics: (page size of 16384 bytes)\nPages free:                               10000.\nPages active:                            500000.\nPages inactive:                           20000.\nPages speculative:                         3000.\nPages purgeable:                           7000.\n";
        assert_eq!(parse_vm_stat(out), Some((10_000 + 20_000 + 3_000 + 7_000) * 16384));
        assert_eq!(parse_vm_stat("garbage"), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn this_computer() {
        assert!(total().unwrap() >= available().unwrap());
        assert!(own_rss_mb().unwrap() > 0);
    }
}
