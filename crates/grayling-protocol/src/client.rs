//! A blocking client of the engine host, for the command line and the desktop app: `Client::connect_or_start` finds the host
//! or starts one (`grayling serve`, detached), says hello, and replaces a host that is older than the client's own program.
//! Requests may be made from any thread; each is answered by its id. Events go to a callback, on the reader's thread.
//!
//! On Windows the pipe is opened by the `interprocess` crate, which uses overlapped I/O: the reader thread and the callers
//! then do not block each other.

use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::messages::*;
use crate::paths::{Paths, Socket};

#[derive(Debug)]
pub enum ClientError {
    Io(io::Error),
    /// The host answered with an error.
    Remote(WireError),
    /// The connection ended.
    Closed,
    /// No answer in time.
    Timeout,
    /// The host could not be found or started.
    Start(String),
    /// The host said something that does not fit the protocol.
    Protocol(String),
}

impl std::fmt::Display for ClientError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ClientError::Io(e) => write!(f, "{e}"),
            ClientError::Remote(e) => write!(f, "{e}"),
            ClientError::Closed => write!(f, "the engine host ended the connection"),
            ClientError::Timeout => write!(f, "the engine host did not answer in time"),
            ClientError::Start(s) | ClientError::Protocol(s) => write!(f, "{s}"),
        }
    }
}

impl std::error::Error for ClientError {}

impl From<io::Error> for ClientError {
    fn from(e: io::Error) -> Self {
        ClientError::Io(e)
    }
}

impl ClientError {
    /// The code of an error the host answered with.
    pub fn code(&self) -> Option<&str> {
        match self {
            ClientError::Remote(e) => Some(&e.code),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Options {
    /// Who this is: `hydor`, `desktop`, `cli`, or a name of one's own.
    pub client: String,
    /// Tells two copies of one client apart (empty for one).
    pub instance: String,
    /// The client's own version.
    pub version: String,
    /// The `grayling` program to start when nothing answers (and to replace an older host with). None: never start.
    pub program: Option<PathBuf>,
    /// The version of that program.
    pub engine: String,
    /// Where the socket is. None: by the rules, from the environment. Paths that the environment would not give are passed to the
    /// program as `GRAYLING_HOME` (the data folder).
    pub paths: Option<Paths>,
    /// Environment for the program, besides the short list it is given (names beginning with `GRAYLING` are passed on).
    pub env: Vec<(String, String)>,
    /// Arguments after `serve` (for tests).
    pub serve_args: Vec<String>,
    /// How long to try to connect to a host that is starting: 15 s.
    pub start_timeout: Duration,
    /// How long to wait for an answer: 30 s.
    pub request_timeout: Duration,
}

impl Options {
    pub fn new(client: &str, version: &str) -> Options {
        Options {
            client: client.into(),
            instance: String::new(),
            version: version.into(),
            program: None,
            engine: version.into(),
            paths: None,
            env: Vec::new(),
            serve_args: Vec::new(),
            start_timeout: Duration::from_secs(15),
            request_timeout: Duration::from_secs(30),
        }
    }
}

type Waiter = SyncSender<Result<Value, ClientError>>;
type EventFn = Arc<dyn Fn(Event) + Send + Sync>;

struct Shared {
    writer: Mutex<Box<dyn Write + Send>>,
    pending: Mutex<HashMap<String, Waiter>>,
    next: AtomicU64,
    closed: AtomicBool,
    on_close: Mutex<Vec<Box<dyn FnOnce() + Send>>>,
    closer: Box<dyn Fn() + Send + Sync>,
}

impl Shared {
    fn close(&self) {
        if self.closed.swap(true, Ordering::SeqCst) {
            return;
        }
        (self.closer)();
        let pending: Vec<Waiter> = self.pending.lock().unwrap().drain().map(|(_, w)| w).collect();
        for w in pending {
            let _ = w.try_send(Err(ClientError::Closed));
        }
        let fs: Vec<_> = self.on_close.lock().unwrap().drain(..).collect();
        for f in fs {
            f();
        }
    }
}

/// What a reconnect puts back.
#[derive(Default, Clone)]
struct Restore {
    watch: Option<Vec<String>>,
    claim: Option<Vec<App>>,
    provide: Option<Provide>,
}

pub struct Client {
    shared: Arc<Shared>,
    opts: Options,
    on_event: EventFn,
    hello: HelloAnswer,
    restore: Mutex<Restore>,
}

impl Drop for Client {
    fn drop(&mut self) {
        self.bye();
        self.shared.close();
    }
}

impl Client {
    /// Tells the host that this client is done, so that it lets go of the connection at once (best effort: an older host says the op is not
    /// known, which is no harm). A pipe on Windows is not closed by dropping what writes to it while a thread still waits for what comes back.
    fn bye(&self) {
        if self.is_closed() {
            return;
        }
        let id = self.shared.next.fetch_add(1, Ordering::SeqCst);
        let line = format!("{{\"id\":{id},\"op\":\"bye\"}}\n");
        if let Ok(mut w) = self.shared.writer.try_lock() {
            let _ = w.write_all(line.as_bytes()).and_then(|_| w.flush());
        }
    }
}

// ---- the stream ---------------------------------------------------------------------------------------------------------

struct Connection {
    reader: Box<dyn Read + Send>,
    writer: Box<dyn Write + Send>,
    closer: Box<dyn Fn() + Send + Sync>,
}

#[cfg(unix)]
fn connect_stream(socket: &Socket) -> io::Result<Connection> {
    use std::os::unix::net::UnixStream;
    let Socket::Unix(path) = socket else { return Err(io::Error::other("a pipe on Unix")) };
    let s = UnixStream::connect(path)?;
    let (r, w, c) = (s.try_clone()?, s.try_clone()?, s);
    Ok(Connection { reader: Box::new(r), writer: Box::new(w), closer: Box::new(move || drop(c.shutdown(std::net::Shutdown::Both))) })
}

#[cfg(windows)]
fn connect_stream(socket: &Socket) -> io::Result<Connection> {
    use interprocess::local_socket::{GenericFilePath, Stream, ToFsName, prelude::*};
    let Socket::Pipe(name) = socket else { return Err(io::Error::other("a socket file on Windows")) };
    let stream = Stream::connect(name.as_str().to_fs_name::<GenericFilePath>()?)?;
    // `&Stream` reads and writes (overlapped I/O: one thread reading does not stop another writing), so one stream is shared by
    // the reader's thread and the writer. It closes when both are dropped; the reader's thread ends with the host's end of the pipe.
    struct Half(std::sync::Arc<Stream>);
    impl Read for Half {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            (&*self.0).read(buf)
        }
    }
    impl Write for Half {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            (&*self.0).write(buf)
        }
        fn flush(&mut self) -> io::Result<()> {
            (&*self.0).flush()
        }
    }
    let s = std::sync::Arc::new(stream);
    Ok(Connection { reader: Box::new(Half(s.clone())), writer: Box::new(Half(s)), closer: Box::new(|| {}) })
}

// ---- finding or starting the host ----------------------------------------------------------------------------------------

const KEEP_ENV: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LANG",
    "LC_ALL",
    "TMPDIR",
    "XDG_RUNTIME_DIR",
    "XDG_DATA_HOME",
    "XDG_CACHE_HOME",
    "SYSTEMROOT",
    "USERPROFILE",
    "LOCALAPPDATA",
    "APPDATA",
    "TEMP",
    "TMP",
    "HF_ENDPOINT",
];

/// How the program that was started is doing.
#[derive(Clone)]
enum Started {
    /// `Command::spawn` has not come back yet (macOS: see `spawn_host`), or the program runs.
    Running,
    /// It could not be started (macOS: elsewhere `spawn_host` returns that as its error).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Failed(String),
    /// It ended.
    Ended(std::process::ExitStatus),
}

struct Spawned {
    state: Arc<Mutex<Started>>,
}

/// Starts `grayling serve` detached from this process: its own process group (Windows: no console), no stdio, a short
/// environment.
///
/// On macOS the start is made on a thread of its own, and this returns at once: `Command::spawn` waits until the child has run `exec`, by
/// reading a pipe that the child's copy closes then. On macOS that pipe is made and marked close-on-exec in two steps, and a
/// process that is started by another thread between them (any thread's: ours, or the program's own) gets the pipe's other end
/// and keeps it, however it ends up. When that is a host, which lives for hours, the `spawn` that made the pipe waits until the
/// host ends. A client that waited for `spawn` would then wait as long, though the host it started is up and answering; so it does
/// not wait: `connect_starting` goes on trying the socket, and ends at its deadline.
fn spawn_host(opts: &Options) -> Result<Spawned, ClientError> {
    let program = opts
        .program
        .as_ref()
        .ok_or_else(|| ClientError::Start("the engine host is not running, and no program to start it was given".into()))?
        .clone();
    let mut cmd = Command::new(&program);
    cmd.arg("serve").args(&opts.serve_args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).env_clear();
    for (k, v) in std::env::vars_os() {
        let name = k.to_string_lossy();
        if KEEP_ENV.iter().any(|x| name.eq_ignore_ascii_case(x)) || name.starts_with("GRAYLING") {
            cmd.env(&k, v);
        }
    }
    // A client given other paths than the environment's tells the program where its data is (the same folder: the rules then give the
    // same socket), so that the host it starts is the one it connects to, never one in the person's own folder.
    if let Some(p) = &opts.paths
        && Paths::resolve().ok().as_ref() != Some(p)
    {
        cmd.env("GRAYLING_HOME", &p.data);
    }
    for (k, v) in &opts.env {
        cmd.env(k, v);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Where a descriptor made by another thread's `spawn` can be given to this child (macOS: see above), every descriptor but
        // the three standard ones is marked close-on-exec between fork and exec, so that none of them is kept by the host. (Not
        // closed: the pipe that `spawn` itself waits on must stay, to be closed by the exec.)
        #[cfg(target_os = "macos")]
        let last_fd: libc::c_int = {
            // SAFETY: getdtablesize has no arguments and cannot fail.
            #[allow(unsafe_code)]
            let n = unsafe { libc::getdtablesize() };
            n.clamp(256, 65536)
        };
        // A session of its own, so that the host does not end with the terminal of whoever started it (SIGHUP goes to the session's
        // processes), and is no member of the client's process group (a Ctrl-C of the client's does not reach it).
        // SAFETY: `setsid` and `fcntl` are async-signal-safe and touch no memory of the program, so they may run between fork and exec.
        #[allow(unsafe_code)]
        unsafe {
            cmd.pre_exec(move || {
                if libc::setsid() < 0 {
                    // Already the leader of a group (it cannot be, in a new child, but if it is): its own group is as good.
                    libc::setpgid(0, 0);
                }
                #[cfg(target_os = "macos")]
                for fd in 3..last_fd {
                    // A descriptor that is not open fails, which is no harm.
                    libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
                }
                Ok(())
            });
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW
        cmd.creation_flags(0x0000_0008 | 0x0000_0200 | 0x0800_0000);
    }
    let state = Arc::new(Mutex::new(Started::Running));
    // Waited for, so that the child does not stay a zombie when it ends while this process goes on.
    fn wait_for(mut child: std::process::Child, st: Arc<Mutex<Started>>) {
        if let Ok(s) = child.wait() {
            *st.lock().unwrap() = Started::Ended(s);
        }
    }
    // macOS only, where the race is: the start is made on a thread of its own (see above).
    #[cfg(target_os = "macos")]
    {
        let st = state.clone();
        let made = std::thread::Builder::new().name("grayling-client-spawn".into()).spawn(move || match cmd.spawn() {
            Err(e) => *st.lock().unwrap() = Started::Failed(format!("cannot start {}: {e}", program.display())),
            Ok(child) => wait_for(child, st),
        });
        made.map_err(|e| ClientError::Start(format!("cannot start a thread to start the engine host: {e}")))?;
    }
    // Everywhere else the start is made here, as it always was: it comes back at once, and a failure is the error.
    #[cfg(not(target_os = "macos"))]
    {
        #[cfg(windows)]
        let held = windows_std_handles::uninherit();
        let spawned = cmd.spawn();
        #[cfg(windows)]
        windows_std_handles::restore(held);
        let child = spawned.map_err(|e| ClientError::Start(format!("cannot start {}: {e}", program.display())))?;
        let st = state.clone();
        std::thread::spawn(move || wait_for(child, st));
    }
    Ok(Spawned { state })
}

/// Windows starts a child with every inheritable handle of this process, not only the three it is given. This process's own standard
/// handles may be the ends of a pipe that whoever started it reads (`grayling suggest | jq`): a host that holds one keeps the reader
/// from ever seeing the end of the pipe, until the host ends. So that the host does not get them, they are made not inheritable for
/// the time of the start, and put back after it (a program that uses this library keeps its handles as they were).
#[cfg(windows)]
mod windows_std_handles {
    use windows_sys::Win32::Foundation::{GetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, SetHandleInformation};
    use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE};

    /// Clears the inherit flag of the standard handles that have it, and returns those, to be given back to `restore`.
    #[allow(unsafe_code)]
    pub fn uninherit() -> Vec<HANDLE> {
        let mut cleared: Vec<HANDLE> = Vec::new();
        for id in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            // SAFETY: `GetStdHandle` only reads the process's table of standard handles.
            let h = unsafe { GetStdHandle(id) };
            // No handle (a program without a console or streams), or none that can be used; and the same handle for two of the ids.
            if h.is_null() || h == INVALID_HANDLE_VALUE || cleared.contains(&h) {
                continue;
            }
            let mut flags = 0u32;
            // SAFETY: `h` was given by `GetStdHandle`, and `flags` is a place for one u32. A handle that is not valid makes the call
            // fail, and it is then left alone. Clearing the flag changes no data of this program.
            let inheritable = unsafe { GetHandleInformation(h, &mut flags) } != 0 && flags & HANDLE_FLAG_INHERIT != 0;
            if inheritable && unsafe { SetHandleInformation(h, HANDLE_FLAG_INHERIT, 0) } != 0 {
                cleared.push(h);
            }
        }
        cleared
    }

    /// Makes the handles inheritable again, exactly the ones `uninherit` changed.
    #[allow(unsafe_code)]
    pub fn restore(cleared: Vec<HANDLE>) {
        for h in cleared {
            // SAFETY: the handle was valid in `uninherit` a moment ago; if it has been closed since, the call fails, and nothing is done.
            unsafe { SetHandleInformation(h, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) };
        }
    }
}

fn paths_of(opts: &Options) -> Result<Paths, ClientError> {
    match &opts.paths {
        Some(p) => Ok(p.clone()),
        None => Paths::resolve().map_err(ClientError::Io),
    }
}

/// Connects to the host that is running: at the socket the rules give, else at the one the host says it listens on in `engine.json`
/// (a client whose environment differs from the one that started the host computes another address, on Linux). The error is the
/// first one's.
fn connect_any(paths: &Paths) -> io::Result<Connection> {
    match connect_stream(&paths.socket) {
        Ok(c) => Ok(c),
        Err(e) => match paths.announced_socket() {
            Some(other) => connect_stream(&other).map_err(|_| e),
            None => Err(e),
        },
    }
}

/// Connects, starting the host when nothing answers anywhere, and trying again every 50 ms until `opts.start_timeout`.
/// A `serve` that ends with code 0 or 3 found the lock held: another is starting, and it is waited for; one that ends with
/// another code could not start, and that is the error. When the one started has ended and nothing answers yet (the host that
/// held the lock was ending), another is started, at most twice a second.
fn connect_starting(opts: &Options, paths: &Paths) -> Result<Connection, ClientError> {
    match connect_any(paths) {
        Ok(c) => return Ok(c),
        Err(_) if opts.program.is_none() => return Err(ClientError::Start("the engine host is not running".into())),
        Err(_) => {}
    }
    let deadline = Instant::now() + opts.start_timeout;
    let mut spawned = spawn_host(opts)?;
    let mut last_spawn = Instant::now();
    let mut last_err: String;
    loop {
        std::thread::sleep(Duration::from_millis(50));
        match connect_any(paths) {
            Ok(c) => return Ok(c),
            Err(e) => last_err = e.to_string(),
        }
        let started = spawned.state.lock().unwrap().clone();
        if let Started::Failed(why) = started {
            // One more try: it may be up already (another client's start, or an earlier one of ours).
            if let Ok(c) = connect_any(paths) {
                return Ok(c);
            }
            return Err(ClientError::Start(why));
        }
        if let Started::Ended(status) = started {
            match status.code() {
                Some(0) | Some(3) => {
                    if last_spawn.elapsed() >= Duration::from_millis(500) {
                        spawned = spawn_host(opts)?;
                        last_spawn = Instant::now();
                    }
                }
                other => {
                    // One more try: the socket may have come up as it ended.
                    if let Ok(c) = connect_any(paths) {
                        return Ok(c);
                    }
                    return Err(ClientError::Start(format!(
                        "the engine host could not start (exit {})",
                        other.map_or("by a signal".into(), |c| c.to_string())
                    )));
                }
            }
        }
        if Instant::now() >= deadline {
            return Err(ClientError::Start(format!("the engine host did not answer in {} s ({last_err})", opts.start_timeout.as_secs())));
        }
    }
}

// ---- the client ----------------------------------------------------------------------------------------------------------

fn read_line_limited<R: BufRead>(r: &mut R, buf: &mut String) -> io::Result<usize> {
    buf.clear();
    let mut limited = r.take(MAX_LINE as u64 + 2);
    let n = limited.read_line(buf)?;
    if n > MAX_LINE + 1 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "a line longer than the protocol allows"));
    }
    Ok(n)
}

impl Client {
    /// Connects and says hello, on a connection that exists.
    fn handshake(conn: Connection, opts: &Options, on_event: EventFn) -> Result<Client, ClientError> {
        let shared = Arc::new(Shared {
            writer: Mutex::new(conn.writer),
            pending: Mutex::new(HashMap::new()),
            next: AtomicU64::new(1),
            closed: AtomicBool::new(false),
            on_close: Mutex::new(Vec::new()),
            closer: conn.closer,
        });
        let sh = shared.clone();
        let ev = on_event.clone();
        let mut reader = BufReader::new(conn.reader);
        std::thread::Builder::new()
            .name("grayling-client-reader".into())
            .spawn(move || {
                let mut line = String::new();
                loop {
                    match read_line_limited(&mut reader, &mut line) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {}
                    }
                    let Ok(v) = serde_json::from_str::<Value>(line.trim_end()) else { continue };
                    if v.get("event").is_some() {
                        if let Some(e) = Event::from_value(v) {
                            ev(e);
                        }
                        continue;
                    }
                    let Some(id) = v.get("id") else { continue };
                    let key = id_key(id);
                    let waiter = sh.pending.lock().unwrap().remove(&key);
                    if let Some(w) = waiter {
                        let r = match v.get("error") {
                            Some(e) => {
                                let mut err: WireError =
                                    serde_json::from_value(e.clone()).unwrap_or_else(|_| WireError::new(code::FAILED, e.to_string()));
                                if err.code == code::PROTOCOL
                                    && let Some(p) = v.get("protocols")
                                {
                                    err.message = format!("{} (the host speaks protocols {p})", err.message);
                                }
                                Err(ClientError::Remote(err))
                            }
                            None => Ok(v),
                        };
                        let _ = w.try_send(r);
                    }
                }
                sh.close();
            })
            .map_err(ClientError::Io)?;
        let hello = Hello {
            protocol: PROTOCOL,
            client: opts.client.clone(),
            instance: opts.instance.clone(),
            version: opts.version.clone(),
            engine: opts.engine.clone(),
        };
        let mut client = Client {
            shared,
            opts: opts.clone(),
            on_event,
            hello: HelloAnswer { protocol: 0, engine: String::new(), pid: 0 },
            restore: Mutex::new(Restore::default()),
        };
        let v = client.request_with("hello", serde_json::to_value(&hello).unwrap_or_default(), Duration::from_secs(10))?;
        client.hello = serde_json::from_value(v).map_err(|e| ClientError::Protocol(format!("hello: {e}")))?;
        Ok(client)
    }

    /// Connects to the host that is running; never starts one.
    pub fn connect(opts: &Options, on_event: impl Fn(Event) + Send + Sync + 'static) -> Result<Client, ClientError> {
        let paths = paths_of(opts)?;
        let conn = connect_any(&paths).map_err(|e| ClientError::Start(format!("the engine host is not running ({e})")))?;
        Client::handshake(conn, opts, Arc::new(on_event))
    }

    /// Connects to the host, starting `opts.program` when none answers. A host older than `opts.engine` is asked to hand over
    /// (`replace`) and the client's own program is started in its place; one that was started less than 10 s ago refuses
    /// (`busy`), and then the older host is used.
    pub fn connect_or_start(opts: &Options, on_event: impl Fn(Event) + Send + Sync + 'static) -> Result<Client, ClientError> {
        Client::connect_or_start_with(opts, Arc::new(on_event))
    }

    fn connect_or_start_with(opts: &Options, on_event: EventFn) -> Result<Client, ClientError> {
        let paths = paths_of(opts)?;
        let mut replaced = false;
        for _ in 0..3 {
            let conn = connect_starting(opts, &paths)?;
            let client = Client::handshake(conn, opts, on_event.clone())?;
            let older = version_cmp(&opts.engine, &client.hello.engine) == std::cmp::Ordering::Greater;
            if !older || opts.program.is_none() || replaced {
                return Ok(client);
            }
            match client.request("replace", json!({ "engine": opts.engine })) {
                Ok(_) => {
                    replaced = true;
                    // The host lets go of the lock and then closes the connections: when this one closes, ours may start.
                    let (tx, rx) = mpsc::channel();
                    client.on_close(move || {
                        let _ = tx.send(());
                    });
                    let _ = rx.recv_timeout(Duration::from_secs(10));
                }
                // Too young to hand over, or it will not: it serves this client, as an older host serves a newer client.
                Err(_) => return Ok(client),
            }
        }
        Err(ClientError::Start("the engine host did not hand over".into()))
    }

    /// Connects again, after the connection ended, and puts back what was watched, claimed and provided.
    pub fn reconnect(&self) -> Result<Client, ClientError> {
        let c = Client::connect_or_start_with(&self.opts, self.on_event.clone())?;
        let r = self.restore.lock().unwrap().clone();
        if let Some(w) = r.watch {
            c.watch(&w.iter().map(String::as_str).collect::<Vec<_>>())?;
        }
        if let Some(a) = r.claim {
            c.claim(&a)?;
        }
        if let Some(p) = r.provide {
            c.provide(p.on, p.typed_at)?;
        }
        Ok(c)
    }

    /// What the host said in hello.
    pub fn host(&self) -> &HelloAnswer {
        &self.hello
    }

    pub fn is_closed(&self) -> bool {
        self.shared.closed.load(Ordering::SeqCst)
    }

    /// Runs `f` (once, on some thread) when the connection ends; at once when it has.
    pub fn on_close(&self, f: impl FnOnce() + Send + 'static) {
        let mut g = self.shared.on_close.lock().unwrap();
        if self.is_closed() {
            drop(g);
            f();
        } else {
            g.push(Box::new(f));
        }
    }

    /// Ends the connection.
    pub fn close(&self) {
        self.bye();
        self.shared.close();
    }

    /// A request and its answer (an object with the id): `fields` is an object, or null.
    pub fn request(&self, op: &str, fields: Value) -> Result<Value, ClientError> {
        self.request_with(op, fields, self.opts.request_timeout)
    }

    pub fn request_with(&self, op: &str, fields: Value, timeout: Duration) -> Result<Value, ClientError> {
        if self.is_closed() {
            return Err(ClientError::Closed);
        }
        let id = self.shared.next.fetch_add(1, Ordering::SeqCst);
        let mut m = match fields {
            Value::Object(m) => m,
            _ => Map::new(),
        };
        m.insert("id".into(), json!(id));
        m.insert("op".into(), op.into());
        let (tx, rx): (Waiter, Receiver<_>) = mpsc::sync_channel(1);
        self.shared.pending.lock().unwrap().insert(id.to_string(), tx);
        let mut line = Value::Object(m).to_string();
        line.push('\n');
        let written = {
            let mut w = self.shared.writer.lock().unwrap();
            w.write_all(line.as_bytes()).and_then(|_| w.flush())
        };
        if let Err(e) = written {
            self.shared.pending.lock().unwrap().remove(&id.to_string());
            self.shared.close();
            return Err(ClientError::Io(e));
        }
        match rx.recv_timeout(timeout) {
            Ok(r) => r,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                self.shared.pending.lock().unwrap().remove(&id.to_string());
                Err(ClientError::Timeout)
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(ClientError::Closed),
        }
    }

    /// The id the next request will have (to cancel it from another thread, ask first).
    pub fn next_id(&self) -> u64 {
        self.shared.next.load(Ordering::SeqCst)
    }

    fn typed<T: DeserializeOwned>(&self, op: &str, fields: Value) -> Result<T, ClientError> {
        let v = self.request(op, fields)?;
        serde_json::from_value(v).map_err(|e| ClientError::Protocol(format!("{op}: {e}")))
    }

    // ---- the requests, typed ----

    pub fn warm(&self) -> Result<StateAnswer, ClientError> {
        self.typed("warm", Value::Null)
    }

    pub fn state(&self) -> Result<StateAnswer, ClientError> {
        self.typed("state", Value::Null)
    }

    /// Try again now: the failures the host holds are forgotten, and set-up and the language model's download start at once (a download
    /// goes on from what is there). The state.
    pub fn retry(&self) -> Result<StateAnswer, ClientError> {
        self.typed("retry", Value::Null)
    }

    /// Changes settings (a part of them); the state.
    pub fn set(&self, settings: Value) -> Result<StateAnswer, ClientError> {
        self.typed("set", json!({ "settings": settings }))
    }

    pub fn watch(&self, events: &[&str]) -> Result<(), ClientError> {
        self.request("watch", json!({ "events": events }))?;
        self.restore.lock().unwrap().watch = Some(events.iter().map(|s| s.to_string()).collect());
        Ok(())
    }

    pub fn claim(&self, apps: &[App]) -> Result<(), ClientError> {
        self.request("claim", json!({ "apps": apps }))?;
        self.restore.lock().unwrap().claim = Some(apps.to_vec());
        Ok(())
    }

    pub fn provide(&self, on: bool, typed_at: u64) -> Result<(), ClientError> {
        self.request("provide", json!({ "on": on, "typed_at": typed_at }))?;
        self.restore.lock().unwrap().provide = Some(Provide { on, typed_at });
        Ok(())
    }

    pub fn session(&self, feed: &SessionFeed) -> Result<(), ClientError> {
        self.request("session", serde_json::to_value(feed).unwrap_or_default()).map(drop)
    }

    pub fn suggest(&self, req: &SuggestRequest) -> Result<Suggestion, ClientError> {
        let v = self.request("suggest", serde_json::to_value(req).unwrap_or_default())?;
        Client::suggestion(v)
    }

    /// Starts a suggestion on another thread of the caller's choosing: sends it, and returns the id (to `cancel`) with the
    /// receiver of the answer.
    pub fn suggest_async(&self, req: &SuggestRequest) -> Result<(u64, Receiver<Result<Suggestion, ClientError>>), ClientError> {
        self.ask_async("suggest", serde_json::to_value(req).unwrap_or_default(), Client::suggestion)
    }

    /// `correct`: the sentence the person has just finished, fixed (or improved). Waits for the answer (about 0.6 s).
    pub fn correct(&self, req: &CorrectRequest) -> Result<Corrected, ClientError> {
        let v = self.request("correct", serde_json::to_value(req).unwrap_or_default())?;
        Client::corrected(v)
    }

    /// `correct`, started: sends it and returns the id (to `cancel`) with the receiver of the answer.
    pub fn correct_async(&self, req: &CorrectRequest) -> Result<(u64, Receiver<Result<Corrected, ClientError>>), ClientError> {
        self.ask_async("correct", serde_json::to_value(req).unwrap_or_default(), Client::corrected)
    }

    /// Sends a request with an id of the client's own and returns that id with the receiver of the converted answer.
    fn ask_async<T: Send + 'static>(
        &self,
        op: &str,
        body: Value,
        convert: fn(Value) -> Result<T, ClientError>,
    ) -> Result<(u64, Receiver<Result<T, ClientError>>), ClientError> {
        if self.is_closed() {
            return Err(ClientError::Closed);
        }
        let id = self.shared.next.fetch_add(1, Ordering::SeqCst);
        let mut m = match body {
            Value::Object(m) => m,
            _ => Map::new(),
        };
        m.insert("id".into(), json!(id));
        m.insert("op".into(), op.into());
        let (tx, rx): (Waiter, Receiver<_>) = mpsc::sync_channel(1);
        self.shared.pending.lock().unwrap().insert(id.to_string(), tx);
        let mut line = Value::Object(m).to_string();
        line.push('\n');
        {
            let mut w = self.shared.writer.lock().unwrap();
            if let Err(e) = w.write_all(line.as_bytes()).and_then(|_| w.flush()) {
                self.shared.pending.lock().unwrap().remove(&id.to_string());
                self.shared.close();
                return Err(ClientError::Io(e));
            }
        }
        let (otx, orx) = mpsc::channel();
        std::thread::spawn(move || {
            let r = match rx.recv() {
                Ok(Ok(v)) => convert(v),
                Ok(Err(e)) => Err(e),
                Err(_) => Err(ClientError::Closed),
            };
            let _ = otx.send(r);
        });
        Ok((id, orx))
    }

    fn corrected(v: Value) -> Result<Corrected, ClientError> {
        if let Some(why) = v.get("none").and_then(Value::as_str) {
            return Ok(Corrected::None(why.to_string()));
        }
        serde_json::from_value(v).map(|c| Corrected::Correction(Box::new(c))).map_err(|e| ClientError::Protocol(format!("correct: {e}")))
    }

    fn suggestion(v: Value) -> Result<Suggestion, ClientError> {
        if let Some(why) = v.get("none").and_then(Value::as_str) {
            return Ok(Suggestion::None(why.to_string()));
        }
        serde_json::from_value(v).map(|a| Suggestion::Answer(Box::new(a))).map_err(|e| ClientError::Protocol(format!("suggest: {e}")))
    }

    pub fn cancel(&self, target: u64) -> Result<(), ClientError> {
        self.request("cancel", json!({ "target": target })).map(drop)
    }

    /// Adds counts (and judged guesses); this client's usage and thresholds.
    pub fn usage(&self, counts: &Counts, judged: Option<&Judged>) -> Result<(Usage, Thresholds), ClientError> {
        let mut f = json!({ "counts": counts });
        if let Some(j) = judged {
            f["judged"] = serde_json::to_value(j).unwrap_or_default();
        }
        let v = self.request("usage", f)?;
        let u = serde_json::from_value(v.get("usage").cloned().unwrap_or_default())
            .map_err(|e| ClientError::Protocol(format!("usage: {e}")))?;
        let t = serde_json::from_value(v.get("thresholds").cloned().unwrap_or_default())
            .map_err(|e| ClientError::Protocol(format!("usage: {e}")))?;
        Ok((u, t))
    }

    pub fn keep(&self, word: &str) -> Result<u64, ClientError> {
        let v = self.request("keep", json!({ "word": word }))?;
        Ok(v.get("kept").and_then(Value::as_u64).unwrap_or(0))
    }

    pub fn learn(&self, action: LearnAction) -> Result<StateAnswer, ClientError> {
        self.typed("learn", json!({ "action": action }))
    }

    pub fn info(&self) -> Result<Info, ClientError> {
        self.typed("info", Value::Null)
    }

    /// Asks the host to end.
    pub fn stop(&self) -> Result<(), ClientError> {
        self.request("stop", Value::Null).map(drop)
    }

    /// Asks the host to end when this is the only connection it has (the host decides). `Ok(true)`: it is ending; `Ok(false)`: another
    /// connection is open, and it goes on. Waits at most `limit` for the answer.
    pub fn stop_if_alone(&self, limit: Duration) -> Result<bool, ClientError> {
        let v = self.request_with("stop", json!({ "if_alone": true }), limit)?;
        Ok(v.get("stopping").and_then(Value::as_bool).unwrap_or(true))
    }
}

fn id_key(id: &Value) -> String {
    match id {
        Value::Number(n) => n.to_string(),
        other => other.to_string(),
    }
}

#[allow(dead_code)]
fn _assert_send_sync() {
    fn is<T: Send + Sync>() {}
    is::<Client>();
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    /// A descriptor that this process has open and did not mark close-on-exec (what another thread's `spawn` has for a moment on
    /// macOS) is not in the host that is started.
    #[test]
    fn the_host_does_not_get_an_open_descriptor_of_the_client() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("program.sh");
        let listing = dir.path().join("fds");
        std::fs::write(
            &script,
            "#!/bin/sh\nls /dev/fd > \"$GRAYLING_TEST_LISTING.part\" && mv \"$GRAYLING_TEST_LISTING.part\" \"$GRAYLING_TEST_LISTING\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        // Two descriptors, with numbers high enough for the listing program's own never to be taken for them.
        let mut ends = [0 as libc::c_int; 2];
        // SAFETY: `pipe` fills the two places; F_DUPFD makes copies (without close-on-exec) at 100 or above; all four are closed below.
        #[allow(unsafe_code)]
        let fds = unsafe {
            assert_eq!(libc::pipe(ends.as_mut_ptr()), 0);
            let fds = [libc::fcntl(ends[0], libc::F_DUPFD, 100), libc::fcntl(ends[1], libc::F_DUPFD, 100)];
            libc::close(ends[0]);
            libc::close(ends[1]);
            fds
        };
        assert!(fds.iter().all(|f| *f >= 100));
        let mut o = Options::new("test", "1.0.0");
        o.program = Some(script);
        o.env = vec![("GRAYLING_TEST_LISTING".into(), listing.display().to_string())];
        let _spawned = spawn_host(&o).unwrap();
        let end = Instant::now() + Duration::from_secs(20);
        let text = loop {
            if let Ok(t) = std::fs::read_to_string(&listing) {
                break t;
            }
            assert!(Instant::now() < end, "the program did not run");
            std::thread::sleep(Duration::from_millis(20));
        };
        let open: Vec<&str> = text.split_whitespace().collect();
        for fd in fds {
            assert!(!open.contains(&fd.to_string().as_str()), "descriptor {fd} is open in the host: {open:?}");
        }
        // SAFETY: the descriptors were made above and are not used again.
        #[allow(unsafe_code)]
        unsafe {
            libc::close(fds[0]);
            libc::close(fds[1]);
        }
    }
}
