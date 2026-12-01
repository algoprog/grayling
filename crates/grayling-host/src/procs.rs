//! The programs the host starts (llama-server, a learning run): their process ids are kept in `<data>/pids.json`, they are ended
//! when the host ends, and any that an earlier host left behind (killed with -9, or stopped by a service manager that leaves a
//! service's children running) are ended at the next start, when the process with that id still is what was started (its command
//! line has the marker it was started with). As Hydor's server/suggest/procs.ts does. Not on Windows, where a process's command
//! line cannot be read by id.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Llama,
    Train,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    pid: u32,
    kind: Kind,
    /// A word of its command line that tells it from another program that got the same id (its model's path, its script).
    marker: String,
}

/// A learning run an earlier host left gets this long to save its place before it is killed.
pub const TRAIN_REAP_GRACE: Duration = Duration::from_secs(3 * 60);
const REAP_GRACE: Duration = Duration::from_secs(3);

pub struct Procs {
    file: PathBuf,
    live: Mutex<BTreeMap<u32, Entry>>,
    /// Learning runs an earlier host left that are still saving.
    reaping: Mutex<BTreeSet<u32>>,
}

#[cfg(unix)]
fn signal(pid: u32, sig: i32) -> bool {
    #[allow(unsafe_code)]
    // SAFETY: kill(2) with a process id and a signal number; no memory is touched.
    unsafe {
        libc::kill(pid as i32, sig) == 0
    }
}

/// Asks a process to end (SIGTERM; on Windows it is ended).
pub fn terminate(pid: u32) -> bool {
    #[cfg(unix)]
    {
        signal(pid, libc::SIGTERM)
    }
    #[cfg(windows)]
    {
        kill_windows(pid)
    }
}

/// Makes a child the host starts end when the host ends, however that comes (SIGKILL, a crash, the power of a service manager that
/// kills only the main process): on Linux the kernel sends it SIGKILL when its parent dies. (macOS has no such thing: what the host
/// leaves there is ended by the next host, `Procs::reap`; Windows: [`bind_to_host`].) Linux sends that signal when the *thread* that
/// forked ends, not the process: so [`spawn_with_host`] forks from a thread that lives as long as the process.
#[cfg(target_os = "linux")]
pub fn die_with_host(cmd: &mut tokio::process::Command) {
    #[allow(unsafe_code)]
    // SAFETY: only async-signal-safe calls between fork and exec (prctl, getppid, _exit); the parent that is asked about is this host.
    unsafe {
        let host = libc::getpid();
        cmd.pre_exec(move || {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL as libc::c_ulong, 0, 0, 0);
            // (The host may have gone between the fork and here.)
            if libc::getppid() != host {
                libc::_exit(1);
            }
            Ok(())
        });
    }
}

#[cfg(not(target_os = "linux"))]
pub fn die_with_host(_cmd: &mut tokio::process::Command) {}

type SpawnJob = (tokio::process::Command, tokio::runtime::Handle, std::sync::mpsc::Sender<std::io::Result<tokio::process::Child>>);

/// Starts a command from a thread that lives as long as this process (a thread of its own, made once): with `PR_SET_PDEATHSIG` the child
/// ends when the thread that forked it ends, and a runtime's worker or blocking thread can end while the host lives on.
pub fn spawn_with_host(cmd: tokio::process::Command) -> std::io::Result<tokio::process::Child> {
    static SPAWNER: std::sync::OnceLock<Mutex<std::sync::mpsc::Sender<SpawnJob>>> = std::sync::OnceLock::new();
    let tx = SPAWNER.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<SpawnJob>();
        let _ = std::thread::Builder::new().name("grayling-spawner".into()).spawn(move || {
            while let Ok((mut cmd, handle, reply)) = rx.recv() {
                // (The runtime of whoever asked: a child is registered with its reactor.)
                let _guard = handle.enter();
                let _ = reply.send(cmd.spawn());
            }
        });
        Mutex::new(tx)
    });
    let (rtx, rrx) = std::sync::mpsc::channel();
    let handle = tokio::runtime::Handle::current();
    tx.lock().unwrap().send((cmd, handle, rtx)).map_err(|_| std::io::Error::other("the spawner thread is gone"))?;
    rrx.recv().map_err(|_| std::io::Error::other("the spawner thread is gone"))?
}

/// Where the kernel cannot end the llama-server with the host (macOS: there is no `PR_SET_PDEATHSIG`): a guard, a small process of its own
/// (`grayling __llama-guard HOST LLAMA`, in a group of its own, so that it stays when the host is killed) that ends the llama-server
/// when the host has gone, and itself when the llama-server has.
pub fn guard_llama(llama: u32) {
    #[cfg(all(unix, not(target_os = "linux")))]
    {
        use std::os::unix::process::CommandExt;
        use std::process::{Command, Stdio};
        if let Ok(me) = std::env::current_exe() {
            let _ = Command::new(me)
                .arg("__llama-guard")
                .arg(std::process::id().to_string())
                .arg(llama.to_string())
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .process_group(0)
                .spawn();
        }
    }
    #[cfg(not(all(unix, not(target_os = "linux"))))]
    let _ = llama;
}

/// The guard's work (`grayling __llama-guard HOST LLAMA`): every half second, end when the llama-server is gone (or its pid is another
/// program's now); when the host is gone, kill the llama-server and end. `poll` is for tests.
pub fn run_llama_guard(host: u32, llama: u32, poll: Duration) -> i32 {
    #[cfg(unix)]
    {
        let first = command_line(llama);
        let gone = |pid: u32, was: &Option<String>| !alive(pid) || (was.is_some() && command_line(pid) != *was);
        let host_line = command_line(host);
        loop {
            std::thread::sleep(poll);
            if gone(llama, &first) {
                return 0;
            }
            // A host that is a zombie (killed, its parent has not looked yet) is gone too: its command line is empty.
            if gone(host, &host_line) || (host_line.is_some() && command_line(host).is_none_or(|l| l.trim().is_empty())) {
                kill(llama);
                return 0;
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (host, llama, poll);
        0
    }
}

/// Windows: puts a child in a job that ends it when the host's last handle to the job closes (the host's end, however it comes).
pub fn bind_to_host(pid: u32) {
    #[cfg(windows)]
    {
        use std::sync::OnceLock;
        use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JobObjectExtendedLimitInformation, SetInformationJobObject,
        };
        use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SET_QUOTA, PROCESS_TERMINATE};
        struct Job(HANDLE);
        // SAFETY: a job handle is a number the system keeps; any thread may use it.
        #[allow(unsafe_code)]
        unsafe impl Send for Job {}
        #[allow(unsafe_code)]
        unsafe impl Sync for Job {}
        #[allow(unsafe_code)]
        fn make() -> Option<Job> {
            // SAFETY: a new job object with the one limit set; the handle is kept for the life of the process (its closing is the point).
            unsafe {
                let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if h.is_null() {
                    return None;
                }
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let ok = SetInformationJobObject(
                    h,
                    JobObjectExtendedLimitInformation,
                    &info as *const _ as *const _,
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                );
                if ok == 0 {
                    CloseHandle(h);
                    return None;
                }
                Some(Job(h))
            }
        }
        static JOB: OnceLock<Option<Job>> = OnceLock::new();
        let job = JOB.get_or_init(make);
        if let Some(Job(h)) = job {
            #[allow(unsafe_code)]
            // SAFETY: a handle to the child opened for the job's use only, and closed.
            unsafe {
                let p = OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, pid);
                if !p.is_null() {
                    AssignProcessToJobObject(*h, p);
                    CloseHandle(p);
                }
            }
        }
    }
    #[cfg(not(windows))]
    let _ = pid;
}

/// Ends a process outright.
pub fn kill(pid: u32) -> bool {
    #[cfg(unix)]
    {
        signal(pid, libc::SIGKILL)
    }
    #[cfg(windows)]
    {
        kill_windows(pid)
    }
}

#[cfg(windows)]
fn kill_windows(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess};
    #[allow(unsafe_code)]
    // SAFETY: a handle opened for termination only, and closed.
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

pub fn alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        signal(pid, 0)
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
        #[allow(unsafe_code)]
        // SAFETY: a query-only handle, closed at once.
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            let ok = !h.is_null();
            if ok {
                CloseHandle(h);
            }
            ok
        }
    }
}

/// The command line of a process (its arguments joined by spaces), or None when there is no such process or it cannot be read.
pub fn command_line(pid: u32) -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        let b = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
        Some(String::from_utf8_lossy(&b).replace('\0', " "))
    }
    #[cfg(target_os = "macos")]
    {
        let out = std::process::Command::new("ps").args(["-o", "command=", "-p", &pid.to_string()]).output().ok()?;
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        (!s.is_empty()).then_some(s)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = pid;
        None
    }
}

impl Procs {
    pub fn new(file: &Path) -> Procs {
        Procs { file: file.to_path_buf(), live: Mutex::new(BTreeMap::new()), reaping: Mutex::new(BTreeSet::new()) }
    }

    fn save(&self, live: &BTreeMap<u32, Entry>) {
        if live.is_empty() {
            let _ = fs::remove_file(&self.file);
            return;
        }
        let list: Vec<&Entry> = live.values().collect();
        let _ = write_private(&self.file, &serde_json::to_vec(&list).unwrap_or_default());
    }

    /// Keeps a started program's id.
    pub fn track(&self, kind: Kind, pid: u32, marker: &str) {
        let mut l = self.live.lock().unwrap();
        l.insert(pid, Entry { pid, kind, marker: marker.to_string() });
        self.save(&l);
    }

    /// Forgets it (it ended).
    pub fn untrack(&self, pid: u32) {
        let mut l = self.live.lock().unwrap();
        if l.remove(&pid).is_some() {
            self.save(&l);
        }
    }

    pub fn tracked(&self) -> Vec<u32> {
        self.live.lock().unwrap().keys().copied().collect()
    }

    /// Ends everything that is running, at once: llama-server keeps nothing, so it is killed outright; a learning run gets
    /// SIGTERM, which it answers by saving where it is. Learning runs stay in the file: the next host ends any that outlived this.
    pub fn kill_all(&self) {
        let mut l = self.live.lock().unwrap();
        for (pid, e) in l.iter() {
            match e.kind {
                Kind::Llama => drop(kill(*pid)),
                Kind::Train => drop(terminate(*pid)),
            }
        }
        l.retain(|_, e| e.kind == Kind::Train);
        self.save(&l);
        l.clear();
    }

    /// Whether a learning run an earlier host left is still ending (a new run waits for it: they write the same folder).
    pub fn leftover_training(&self) -> bool {
        let mut r = self.reaping.lock().unwrap();
        r.retain(|p| alive(*p));
        !r.is_empty()
    }

    /// Ends the programs an earlier host left running; how many it ended. One that ignores SIGTERM is killed a few seconds later;
    /// a learning run is given `train_grace` to save its place first.
    pub fn reap_leftovers(&self, grace: Duration, train_grace: Duration) -> usize {
        let list: Vec<Entry> = fs::read(&self.file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let mut ended = 0;
        let me = std::process::id();
        for e in list {
            if e.pid <= 1 || e.pid == me || e.marker.is_empty() || self.live.lock().unwrap().contains_key(&e.pid) {
                continue;
            }
            let Some(cmd) = command_line(e.pid) else { continue };
            if !cmd.contains(&e.marker) || !terminate(e.pid) {
                continue;
            }
            ended += 1;
            let wait = if e.kind == Kind::Train {
                self.reaping.lock().unwrap().insert(e.pid);
                train_grace
            } else {
                grace
            };
            let marker = e.marker.clone();
            let pid = e.pid;
            std::thread::spawn(move || {
                // Polled, so that one that ends at once is not waited for.
                let end = std::time::Instant::now() + wait;
                while std::time::Instant::now() < end && alive(pid) && command_line(pid).is_some_and(|c| c.contains(&marker)) {
                    std::thread::sleep(Duration::from_millis(50));
                }
                if alive(pid) && command_line(pid).is_some_and(|c| c.contains(&marker)) {
                    kill(pid);
                }
            });
        }
        let l = self.live.lock().unwrap();
        self.save(&l);
        ended
    }

    /// `reap_leftovers` with the usual graces.
    pub fn reap(&self) -> usize {
        self.reap_leftovers(REAP_GRACE, TRAIN_REAP_GRACE)
    }
}

/// A file written whole and private (0600).
pub fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".{}.tmp", std::process::id()));
    let tmp = PathBuf::from(tmp);
    let mut o = fs::OpenOptions::new();
    o.create(true).write(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let mut f = o.open(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all().ok();
    drop(f);
    fs::rename(&tmp, path).inspect_err(|_| drop(fs::remove_file(&tmp)))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};

    /// Waits until the process shows `marker` in its command line: `spawn` returns when the child is forked, and until it has run `sh`
    /// its command line is still this test program's (a moment on an idle computer, much longer on a busy one).
    fn shows(c: &std::process::Child, marker: &str) {
        for _ in 0..400 {
            if command_line(c.id()).is_some_and(|l| l.contains(marker)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        panic!("the command line never showed {marker}");
    }

    fn sleeper(marker: &str) -> std::process::Child {
        // `sh -c 'sleep 300; :' marker`: the marker is in its command line. (With one command only, sh execs it on some systems, such as
        // macOS's, and the command line then is `sleep 300`: the `:` keeps sh as the process.)
        let c = Command::new("sh")
            .args(["-c", "sleep 300; :", marker])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        shows(&c, marker);
        c
    }

    fn gone(c: &mut std::process::Child) -> bool {
        for _ in 0..100 {
            if c.try_wait().unwrap().is_some() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }

    #[test]
    fn pids_are_kept_and_forgotten() {
        let d = tempfile::tempdir().unwrap();
        let p = Procs::new(&d.path().join("pids.json"));
        p.track(Kind::Llama, 12345, "model.gguf");
        let v: serde_json::Value = serde_json::from_slice(&fs::read(d.path().join("pids.json")).unwrap()).unwrap();
        assert_eq!(v[0]["pid"], 12345);
        assert_eq!(v[0]["kind"], "llama");
        p.untrack(12345);
        assert!(!d.path().join("pids.json").exists());
    }

    #[test]
    fn kill_all_ends_what_was_started_and_keeps_learning_runs_in_the_file() {
        let d = tempfile::tempdir().unwrap();
        let p = Procs::new(&d.path().join("pids.json"));
        let mut a = sleeper("marker-a-llama");
        let mut b = sleeper("marker-b-train");
        p.track(Kind::Llama, a.id(), "marker-a-llama");
        p.track(Kind::Train, b.id(), "marker-b-train");
        p.kill_all();
        assert!(gone(&mut a) && gone(&mut b));
        let v: serde_json::Value = serde_json::from_slice(&fs::read(d.path().join("pids.json")).unwrap()).unwrap();
        assert_eq!(v.as_array().unwrap().len(), 1);
        assert_eq!(v[0]["kind"], "train");
    }

    #[test]
    fn leftovers_are_ended_only_if_they_are_still_what_was_started() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("pids.json");
        let mut left = sleeper("marker-left-over");
        let mut other = sleeper("something-else-entirely");
        let entries = serde_json::json!([
            {"pid": left.id(), "kind": "llama", "marker": "marker-left-over"},
            // This id now belongs to a program whose command line has not the marker: it must stay.
            {"pid": other.id(), "kind": "llama", "marker": "marker-left-over"},
            {"pid": 1, "kind": "llama", "marker": "init"},
        ]);
        fs::write(&file, entries.to_string()).unwrap();
        let p = Procs::new(&file);
        assert_eq!(p.reap_leftovers(Duration::from_secs(1), Duration::from_secs(1)), 1);
        assert!(gone(&mut left));
        assert!(other.try_wait().unwrap().is_none());
        other.kill().unwrap();
        other.wait().unwrap();
    }

    #[test]
    fn a_leftover_that_ignores_sigterm_is_killed_after_the_grace() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("pids.json");
        let mut stubborn = Command::new("sh")
            .args(["-c", "trap '' TERM; while true; do sleep 0.1; done", "marker-stubborn"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        shows(&stubborn, "marker-stubborn");
        std::thread::sleep(Duration::from_millis(200)); // (and the trap is set)
        fs::write(&file, serde_json::json!([{"pid": stubborn.id(), "kind": "llama", "marker": "marker-stubborn"}]).to_string()).unwrap();
        let p = Procs::new(&file);
        assert_eq!(p.reap_leftovers(Duration::from_millis(300), Duration::from_secs(1)), 1);
        assert!(gone(&mut stubborn));
    }
}
