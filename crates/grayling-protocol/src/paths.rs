//! Where things are: the data and cache folders, and the engine host's socket (docs/protocol.md, "Where").
//!
//! Every rule is a plain function of the system, the environment, and a few facts about the computer (is it a container, the
//! user's id or SID), so that each system's rules are tested on any system.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// A Unix socket path of more than this many bytes does not fit in `sockaddr_un` everywhere (macOS: 104, Linux: 108).
pub const MAX_SOCKET_PATH: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Linux,
    MacOs,
    Windows,
}

impl Os {
    pub fn current() -> Os {
        if cfg!(windows) {
            Os::Windows
        } else if cfg!(target_os = "macos") {
            Os::MacOs
        } else {
            Os::Linux
        }
    }
}

/// Where the host listens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Socket {
    /// A Unix socket file.
    Unix(PathBuf),
    /// A Windows named pipe, `\\.\pipe\grayling-<16 hex digits>`.
    Pipe(String),
}

impl Socket {
    /// What `engine.json` and error messages show.
    pub fn display(&self) -> String {
        match self {
            Socket::Unix(p) => p.display().to_string(),
            Socket::Pipe(n) => n.clone(),
        }
    }
}

/// The facts the rules need that are not in the environment.
#[derive(Debug, Clone)]
pub struct Facts {
    pub os: Os,
    pub container: bool,
    /// The user's id (Unix) or SID (Windows), as text.
    pub user: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    /// Settings, the lock, `engine.json`, the log: private to the person.
    pub data: PathBuf,
    /// Downloaded models.
    pub cache: PathBuf,
    pub socket: Socket,
    /// `<data>/engine.lock`
    pub lock: PathBuf,
    /// `<data>/engine.json`
    pub info: PathBuf,
    /// `<data>/host.log`
    pub log: PathBuf,
    /// `<data>/pids.json`
    pub pids: PathBuf,
}

/// Whether this process runs in a container (Docker leaves `/.dockerenv`).
pub fn in_container() -> bool {
    cfg!(unix) && Path::new("/.dockerenv").exists()
}

/// Whether a path is absolute by the rules of `os`, not of the computer this runs on: `/d` starts one on Linux and macOS, and a drive
/// (`C:\`) on Windows; the XDG rules for Linux folders are the same wherever the code runs.
fn is_absolute(p: &Path, os: Os) -> bool {
    match os {
        Os::Windows => p.is_absolute(),
        Os::Linux | Os::MacOs => p.has_root(),
    }
}

fn hex(bytes: &[u8], digits: usize) -> String {
    let mut s = String::with_capacity(digits);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s.truncate(digits);
    s
}

/// The first `digits` hex digits of the SHA-256 of `input`.
pub fn sha256_hex(input: &str, digits: usize) -> String {
    hex(&Sha256::digest(input.as_bytes()), digits)
}

/// The named pipe's name: `\\.\pipe\grayling-` and the first 16 hex digits of the SHA-256 of the SID, a line feed, and the data
/// folder. (Different people on one computer, and different data folders of one person, get different pipes.)
pub fn pipe_name(sid: &str, data: &Path) -> String {
    format!(r"\\.\pipe\grayling-{}", sha256_hex(&format!("{sid}\n{}", data.display()), 16))
}

impl Paths {
    /// The rules, for a system, an environment (`env`: a name's value, if set) and facts. `Err` when there is no home folder to
    /// start from.
    pub fn resolve_with(facts: &Facts, env: &dyn Fn(&str) -> Option<OsString>) -> io::Result<Paths> {
        let get = |k: &str| env(k).filter(|v| !v.is_empty());
        let home = || get(if facts.os == Os::Windows { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
        let no_home = || io::Error::new(io::ErrorKind::NotFound, "cannot tell where this person's home folder is (HOME is not set)");
        let override_home = get("GRAYLING_HOME").map(PathBuf::from);

        let data = if let Some(h) = &override_home {
            h.clone()
        } else {
            match facts.os {
                Os::Linux => match get("XDG_DATA_HOME").map(PathBuf::from).filter(|p| is_absolute(p, facts.os)) {
                    Some(x) => x.join("grayling"),
                    None => home().ok_or_else(no_home)?.join(".local/share/grayling"),
                },
                Os::MacOs => home().ok_or_else(no_home)?.join("Library/Application Support/Grayling"),
                // Not under AppData: a packaged (Store) app's writes there are redirected into its package, which would give the Store copy and
                // every other client two data folders and two engines; and `%LOCALAPPDATA%\Grayling` is where the setup program installs.
                Os::Windows => home().ok_or_else(no_home)?.join(".grayling"),
            }
        };

        let cache = if override_home.is_some() || (facts.container && facts.os != Os::Windows) {
            data.join("cache")
        } else {
            match facts.os {
                Os::Linux => match get("XDG_CACHE_HOME").map(PathBuf::from).filter(|p| is_absolute(p, facts.os)) {
                    Some(x) => x.join("grayling"),
                    None => home().ok_or_else(no_home)?.join(".cache/grayling"),
                },
                Os::MacOs => home().ok_or_else(no_home)?.join("Library/Caches/Grayling"),
                Os::Windows => data.join("cache"),
            }
        };

        let socket = match facts.os {
            Os::Windows => Socket::Pipe(pipe_name(&facts.user, &data)),
            _ => {
                let runtime = if facts.os == Os::Linux && override_home.is_none() {
                    get("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|p| is_absolute(p, facts.os))
                } else {
                    None
                };
                let path = match runtime {
                    Some(r) => r.join("grayling/engine.sock"),
                    None => data.join("run/engine.sock"),
                };
                if path.as_os_str().len() > MAX_SOCKET_PATH {
                    Socket::Unix(PathBuf::from(format!(
                        "/tmp/grayling-{}-{}/engine.sock",
                        facts.user,
                        sha256_hex(&data.display().to_string(), 12)
                    )))
                } else {
                    Socket::Unix(path)
                }
            }
        };

        Ok(Paths {
            lock: data.join("engine.lock"),
            info: data.join("engine.json"),
            log: data.join("host.log"),
            pids: data.join("pids.json"),
            data,
            cache,
            socket,
        })
    }

    /// This computer's, this person's, read from the environment.
    pub fn resolve() -> io::Result<Paths> {
        let facts = Facts { os: Os::current(), container: in_container(), user: current_user()? };
        Paths::resolve_with(&facts, &|k| std::env::var_os(k))
    }

    /// The paths when `GRAYLING_HOME` is `home` (tests, and a person who keeps everything in one folder), on this system.
    pub fn for_home(home: &Path) -> io::Result<Paths> {
        let facts = Facts { os: Os::current(), container: false, user: current_user()? };
        let home = home.to_path_buf();
        Paths::resolve_with(&facts, &|k| (k == "GRAYLING_HOME").then(|| home.clone().into_os_string()))
    }

    /// The socket that the running host says it listens on (`<data>/engine.json`), when that is not the one the rules give this process.
    /// Two clients of one person and one data folder whose environments differ (a service has no `XDG_RUNTIME_DIR`, a terminal has one)
    /// compute different sockets on Linux, and the host listens on the first one's. None when there is no such file, when it is damaged,
    /// or when what it names is not a socket of this person's kind: not an absolute path, not a socket file, one owned by someone else
    /// (Unix), not one of Grayling's pipes (Windows). Whether anything answers there is for the caller to find out.
    pub fn announced_socket(&self) -> Option<Socket> {
        // A file of a few hundred bytes; anything much larger is not one.
        const MAX_INFO: u64 = 64 * 1024;
        let file = std::fs::File::open(&self.info).ok()?;
        let mut text = String::new();
        io::Read::read_to_string(&mut io::Read::take(file, MAX_INFO), &mut text).ok()?;
        let v: serde_json::Value = serde_json::from_str(&text).ok()?;
        let named = v.get("socket")?.as_str()?;
        let socket = announced_kind(named)?;
        (socket != self.socket).then_some(socket)
    }

    /// The folder the Unix socket file is in.
    pub fn socket_dir(&self) -> Option<&Path> {
        match &self.socket {
            Socket::Unix(p) => p.parent(),
            Socket::Pipe(_) => None,
        }
    }
}

/// A socket named in `engine.json`, when it is of the kind this system's hosts listen on (see `Paths::announced_socket`).
#[cfg(unix)]
fn announced_kind(named: &str) -> Option<Socket> {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    let path = Path::new(named);
    // The longest a `sockaddr_un` takes; an embedded NUL ends a C string early.
    if !path.is_absolute() || named.len() >= 108 || named.contains('\0') {
        return None;
    }
    let meta = std::fs::symlink_metadata(path).ok()?;
    #[allow(unsafe_code)]
    // SAFETY: getuid has no arguments and cannot fail.
    let me = unsafe { libc::getuid() };
    (meta.file_type().is_socket() && meta.uid() == me).then(|| Socket::Unix(path.to_path_buf()))
}

/// The same on Windows: the name of one of Grayling's pipes, `\\.\pipe\grayling-<16 hex digits>`.
#[cfg(windows)]
fn announced_kind(named: &str) -> Option<Socket> {
    let digits = named.strip_prefix(r"\\.\pipe\grayling-")?;
    (digits.len() == 16 && digits.bytes().all(|b| b.is_ascii_hexdigit())).then(|| Socket::Pipe(named.to_string()))
}

/// The user's id (Unix), as text.
#[cfg(unix)]
pub fn current_user() -> io::Result<String> {
    #[allow(unsafe_code)]
    // SAFETY: getuid has no arguments and cannot fail.
    let uid = unsafe { libc::getuid() };
    Ok(uid.to_string())
}

/// The user's SID (Windows), as text such as `S-1-5-21-…`.
#[cfg(windows)]
pub fn current_user() -> io::Result<String> {
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::{CloseHandle, LocalFree};
    use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    #[allow(unsafe_code)]
    // SAFETY: plain Win32 calls with buffers of the sizes they asked for; the token and the string they hand out are freed.
    unsafe {
        let mut token = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut len = 0u32;
        GetTokenInformation(token, TokenUser, null_mut(), 0, &mut len);
        // u64s, so that the buffer is aligned for TOKEN_USER.
        let mut buf = vec![0u64; (len as usize).div_ceil(8).max(1)];
        if GetTokenInformation(token, TokenUser, buf.as_mut_ptr().cast(), len, &mut len) == 0 {
            let e = io::Error::last_os_error();
            CloseHandle(token);
            return Err(e);
        }
        let user = &*(buf.as_ptr() as *const TOKEN_USER);
        let mut s: *mut u16 = null_mut();
        let ok = ConvertSidToStringSidW(user.User.Sid, &mut s);
        CloseHandle(token);
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut n = 0;
        while *s.add(n) != 0 {
            n += 1;
        }
        let sid = String::from_utf16_lossy(std::slice::from_raw_parts(s, n));
        LocalFree(s.cast());
        Ok(sid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
        let m: HashMap<String, String> = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        move |k| m.get(k).map(OsString::from)
    }
    fn facts(os: Os, container: bool) -> Facts {
        Facts { os, container, user: if os == Os::Windows { "S-1-5-21-1-2-3-1001".into() } else { "1000".into() } }
    }

    #[test]
    fn linux_defaults() {
        let p = Paths::resolve_with(&facts(Os::Linux, false), &env(&[("HOME", "/home/a"), ("XDG_RUNTIME_DIR", "/run/user/1000")])).unwrap();
        assert_eq!(p.data, PathBuf::from("/home/a/.local/share/grayling"));
        assert_eq!(p.cache, PathBuf::from("/home/a/.cache/grayling"));
        assert_eq!(p.socket, Socket::Unix("/run/user/1000/grayling/engine.sock".into()));
        assert_eq!(p.lock, PathBuf::from("/home/a/.local/share/grayling/engine.lock"));
    }

    #[test]
    fn linux_xdg_and_no_runtime_dir() {
        let p =
            Paths::resolve_with(&facts(Os::Linux, false), &env(&[("HOME", "/home/a"), ("XDG_DATA_HOME", "/d"), ("XDG_CACHE_HOME", "/c")]))
                .unwrap();
        assert_eq!(p.data, PathBuf::from("/d/grayling"));
        assert_eq!(p.cache, PathBuf::from("/c/grayling"));
        assert_eq!(p.socket, Socket::Unix("/d/grayling/run/engine.sock".into()));
        // A relative XDG folder is ignored, as the XDG rules say.
        let p = Paths::resolve_with(&facts(Os::Linux, false), &env(&[("HOME", "/h"), ("XDG_DATA_HOME", "rel")])).unwrap();
        assert_eq!(p.data, PathBuf::from("/h/.local/share/grayling"));
    }

    #[test]
    fn container_keeps_the_cache_in_the_data_folder() {
        let p = Paths::resolve_with(&facts(Os::Linux, true), &env(&[("HOME", "/root")])).unwrap();
        assert_eq!(p.cache, PathBuf::from("/root/.local/share/grayling/cache"));
    }

    #[test]
    fn macos() {
        let p = Paths::resolve_with(&facts(Os::MacOs, false), &env(&[("HOME", "/Users/a"), ("XDG_RUNTIME_DIR", "/ignored")])).unwrap();
        assert_eq!(p.data, PathBuf::from("/Users/a/Library/Application Support/Grayling"));
        assert_eq!(p.cache, PathBuf::from("/Users/a/Library/Caches/Grayling"));
        // 41 + 14 + 16 bytes: it is under the limit, so it stays in the data folder.
        assert_eq!(p.socket, Socket::Unix("/Users/a/Library/Application Support/Grayling/run/engine.sock".into()));
    }

    #[test]
    fn home_override_is_the_same_on_every_unix() {
        for os in [Os::Linux, Os::MacOs] {
            let p =
                Paths::resolve_with(&facts(os, true), &env(&[("GRAYLING_HOME", "/tmp/g"), ("HOME", "/h"), ("XDG_RUNTIME_DIR", "/run/u")]))
                    .unwrap();
            assert_eq!(p.data, PathBuf::from("/tmp/g"));
            assert_eq!(p.cache, PathBuf::from("/tmp/g/cache"));
            assert_eq!(p.socket, Socket::Unix("/tmp/g/run/engine.sock".into()));
        }
    }

    #[test]
    fn a_long_socket_path_moves_to_tmp() {
        let long = format!("/tmp/{}", "x".repeat(90));
        let p = Paths::resolve_with(&facts(Os::Linux, false), &env(&[("GRAYLING_HOME", &long)])).unwrap();
        let Socket::Unix(s) = &p.socket else { panic!() };
        let want = format!("/tmp/grayling-1000-{}/engine.sock", sha256_hex(&long, 12));
        assert_eq!(s, &PathBuf::from(&want));
        assert!(s.as_os_str().len() < MAX_SOCKET_PATH);
        // Exactly at the limit stays.
        let at = format!("/t/{}", "y".repeat(MAX_SOCKET_PATH - "/t//run/engine.sock".len()));
        let p = Paths::resolve_with(&facts(Os::Linux, false), &env(&[("GRAYLING_HOME", &at)])).unwrap();
        assert!(matches!(&p.socket, Socket::Unix(s) if s.starts_with(&at)));
    }

    #[test]
    fn windows_pipe_depends_on_user_and_folder() {
        let e = env(&[("USERPROFILE", r"C:\Users\a"), ("LOCALAPPDATA", r"C:\Users\a\AppData\Local")]);
        let p = Paths::resolve_with(&facts(Os::Windows, false), &e).unwrap();
        // The person's own folder, not AppData (a packaged app's AppData is redirected; see the rule above).
        assert_eq!(p.data, PathBuf::from(r"C:\Users\a").join(".grayling"));
        assert_eq!(p.cache, p.data.join("cache"));
        let Socket::Pipe(n) = &p.socket else { panic!() };
        assert!(n.starts_with(r"\\.\pipe\grayling-"));
        assert_eq!(n.len(), r"\\.\pipe\grayling-".len() + 16);
        let mut other = facts(Os::Windows, false);
        other.user = "S-1-5-21-9-9-9-1002".into();
        let q = Paths::resolve_with(&other, &e).unwrap();
        assert_ne!(p.socket, q.socket);
        let r = Paths::resolve_with(&facts(Os::Windows, false), &env(&[("USERPROFILE", r"D:\x"), ("GRAYLING_HOME", r"D:\g")])).unwrap();
        assert_ne!(p.socket, r.socket);
    }

    /// Vectors that packages/grayling/test/node-paths.test.ts has too: the Node client must name the same pipe and the same
    /// fallback folder, or it would never find the host.
    #[test]
    fn names_the_node_client_computes_too() {
        assert_eq!(pipe_name("S-1-5-21-1-2-3-1001", Path::new(r"C:\Users\a\.grayling")), r"\\.\pipe\grayling-cc8fb76aecf5cc5e");
        assert_eq!(sha256_hex(&format!("/tmp/{}", "x".repeat(90)), 12), "4e12f28eea80");
    }

    #[test]
    fn no_home_is_an_error() {
        assert!(Paths::resolve_with(&facts(Os::Linux, false), &env(&[])).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn engine_json_names_a_socket_only_when_it_is_a_socket_of_this_person_and_another_than_the_computed() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir_all(&data).unwrap();
        let p = Paths::resolve_with(&facts(Os::Linux, false), &env(&[("HOME", "/h"), ("GRAYLING_HOME", data.to_str().unwrap())])).unwrap();
        let listen = dir.path().join("a.sock");
        let _l = std::os::unix::net::UnixListener::bind(&listen).unwrap();
        let said = |text: String| {
            std::fs::write(&p.info, text).unwrap();
            p.announced_socket()
        };
        assert_eq!(said(format!(r#"{{"pid":1,"socket":"{}"}}"#, listen.display())), Some(Socket::Unix(listen.clone())));
        // The computed one is no news; and files that are damaged, relative, not sockets or not there say nothing.
        assert_eq!(said(format!(r#"{{"socket":"{}"}}"#, p.socket.display())), None);
        for bad in [
            "",
            "{",
            "[]",
            r#"{"socket":3}"#,
            r#"{"socket":"a.sock"}"#,
            r#"{"socket":"/nonexistent/x.sock"}"#,
            r#"{"socket":"/etc/passwd"}"#,
        ] {
            assert_eq!(said(bad.to_string()), None, "{bad}");
        }
        assert_eq!(said(format!(r#"{{"socket":"{}\u0000x"}}"#, listen.display())), None);
        let _ = std::fs::remove_file(&p.info);
        assert_eq!(p.announced_socket(), None);
    }
}
