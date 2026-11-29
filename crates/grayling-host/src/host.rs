//! The host as a whole: the lock, the socket, the service, the accept loop, ending when idle, and the end in good order.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use grayling_protocol::messages::{EngineFile, PROTOCOL};
use grayling_protocol::paths::Paths;
use tokio::sync::{Notify, watch};
use tokio::task::JoinHandle;

use crate::ipc::{BindError, Listener};
use crate::lock::{self, Acquired, Lock};
use crate::log;
use crate::procs::write_private;
use crate::seams::Parts;
use crate::service::{Config, End, Service, Timings};

pub struct HostOptions {
    pub paths: Paths,
    pub version: String,
    pub off: bool,
    pub timings: Timings,
    pub parts: Parts,
}

#[derive(Debug)]
pub enum StartError {
    /// Another host holds the lock (or answers on the socket).
    Busy,
    Io(io::Error),
}

impl std::fmt::Display for StartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StartError::Busy => write!(f, "another engine host is running"),
            StartError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl From<io::Error> for StartError {
    fn from(e: io::Error) -> Self {
        StartError::Io(e)
    }
}

pub struct Host {
    pub service: Arc<Service>,
    paths: Paths,
    lock: Lock,
    accept: JoinHandle<Listener>,
    stop_accept: Arc<Notify>,
    end_rx: watch::Receiver<Option<End>>,
    open: Arc<AtomicUsize>,
    idle: JoinHandle<()>,
}

impl Host {
    /// Takes the lock, binds the socket, and starts serving. Must be called in a tokio runtime.
    pub async fn start(opts: HostOptions) -> Result<Host, StartError> {
        let HostOptions { paths, version, off, timings, parts } = opts;
        lock::private_dir(&paths.data)?;
        log::init(&paths.log);
        let lock = match lock::acquire(&paths.lock)? {
            Acquired::Held(l) => l,
            Acquired::Busy => return Err(StartError::Busy),
        };
        // Holding the lock: a socket that answers is somebody else's; one that does not is left over.
        let listener = match Listener::bind(&paths) {
            Ok(l) => l,
            Err(BindError::InUse) => return Err(StartError::Busy),
            Err(BindError::Io(e)) => return Err(StartError::Io(e)),
        };
        let (end_tx, end_rx) = watch::channel(None);
        let idle_exit = timings.idle_exit;
        let cfg = Config { paths: paths.clone(), timings, version: version.clone(), off };
        let service = Service::new(cfg, parts, tokio::runtime::Handle::current(), end_tx);
        let reaped = service.procs().reap();
        log::line(&format!(
            "started: pid {}, engine {version}, protocol {PROTOCOL}{}",
            std::process::id(),
            if reaped > 0 { format!(", {reaped} left over by an earlier host ended") } else { String::new() }
        ));
        let file = EngineFile { pid: std::process::id(), engine: version, protocol: PROTOCOL, socket: paths.socket.display() };
        let _ = write_private(&paths.info, &serde_json::to_vec(&file).unwrap_or_default());

        let stop_accept = Arc::new(Notify::new());
        let open = Arc::new(AtomicUsize::new(0));
        let accept = {
            let (svc, stop, open) = (service.clone(), stop_accept.clone(), open.clone());
            let mut listener = listener;
            tokio::spawn(async move {
                loop {
                    tokio::select! {
                        _ = stop.notified() => break,
                        r = listener.accept() => match r {
                            Ok(s) => { tokio::spawn(crate::conn::serve(s, svc.clone(), open.clone())); }
                            // A failed accept (too many files, say) is not the end: wait a moment.
                            Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
                        }
                    }
                }
                listener
            })
        };
        // Ends when no client has been connected for a while and nothing is being learned.
        let idle = {
            let svc = service.clone();
            let tick = (idle_exit / 5).clamp(Duration::from_millis(20), Duration::from_secs(5));
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(tick).await;
                    if svc.idle_for().is_some_and(|d| d >= idle_exit) && !svc.learning_active() {
                        log::line("no client for a while: ending");
                        svc.begin_end(End::Idle);
                        return;
                    }
                }
            })
        };
        Ok(Host { service, paths, lock, accept, stop_accept, end_rx, open, idle })
    }

    /// Waits for the end and does it in good order: the socket closes to new clients; what is decoding is finished; the processes
    /// end and learning runs save their place; the socket file and `engine.json` go; the lock is let go of; and only then are the
    /// connections closed, so that a client that sees its connection end can start a host at once and get the lock.
    pub async fn run(mut self) -> End {
        let why = loop {
            if let Some(w) = *self.end_rx.borrow() {
                break w;
            }
            if self.end_rx.changed().await.is_err() {
                break End::Signal;
            }
        };
        log::line(&format!("ending ({why:?})"));
        self.idle.abort();
        self.stop_accept.notify_one();
        if let Ok(listener) = (&mut self.accept).await {
            listener.close();
        }
        let grace = match why {
            End::Replaced => (self.service.cfg.timings.replace_deadline * 6 / 10).min(Duration::from_secs(3)),
            _ => Duration::from_secs(2),
        };
        self.service.shutdown(grace).await;
        let _ = std::fs::remove_file(&self.paths.info);
        self.lock.release();
        self.service.close_all();
        // The answers that were queued go out before the connections close.
        for _ in 0..40 {
            if self.open.load(Ordering::SeqCst) == 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        log::line("ended");
        log::close();
        why
    }

    /// Asks the host to end (a signal).
    pub fn end(&self, why: End) {
        self.service.begin_end(why);
    }
}
