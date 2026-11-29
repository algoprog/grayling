//! A connection that keeps itself up: when the host goes (it was stopped, replaced by a newer program, or killed) a thread of its own
//! connects again (starting the host when it must, after 0.2 s, then longer, up to 5 s), puts back what was watched, claimed and
//! provided, and so a program that holds a client for hours is still connected to the one engine of the computer, and never leaves
//! it to a second one. For the clients that live long and have no loop of their own (the Python package, `grayling try`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::client::{Client, ClientError};

pub struct Kept {
    cur: Mutex<Arc<Client>>,
    closing: AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

impl Kept {
    pub fn new(first: Client) -> Arc<Kept> {
        let k = Arc::new(Kept { cur: Mutex::new(Arc::new(first)), closing: AtomicBool::new(false) });
        Kept::watch(&k);
        k
    }

    /// The connection as it is now (a closed one while the host is being found again).
    pub fn current(&self) -> Arc<Client> {
        lock(&self.cur).clone()
    }

    /// The connection, waiting up to `wait` for a new one when it is down.
    pub fn up(&self, wait: Duration) -> Arc<Client> {
        let end = Instant::now() + wait;
        let mut c = self.current();
        while c.is_closed() && !self.is_closing() && Instant::now() < end {
            thread::sleep(Duration::from_millis(50));
            c = self.current();
        }
        c
    }

    pub fn is_closing(&self) -> bool {
        self.closing.load(Ordering::SeqCst)
    }

    /// Ends the connection for good: it is not connected again (the host goes on).
    pub fn close(&self) {
        self.closing.store(true, Ordering::SeqCst);
        self.current().close();
    }

    fn watch(k: &Arc<Kept>) {
        let l = k.clone();
        k.current().on_close(move || {
            if !l.is_closing() {
                let l2 = l.clone();
                let _ = thread::Builder::new().name("grayling-reconnect".into()).spawn(move || Kept::again(&l2));
            }
        });
    }

    fn again(k: &Arc<Kept>) {
        let mut wait = Duration::from_millis(200);
        while !k.is_closing() {
            thread::sleep(wait);
            match k.current().reconnect() {
                Ok(fresh) => {
                    if k.is_closing() {
                        fresh.close();
                        return;
                    }
                    *lock(&k.cur) = Arc::new(fresh);
                    Kept::watch(k);
                    return;
                }
                Err(_) => wait = (wait * 2).min(Duration::from_secs(5)),
            }
        }
    }

    /// A request: when the connection is down it waits up to 3 s for the new one (as the Node client does), and asks again once.
    pub fn request(&self, op: &str, fields: Value) -> Result<Value, ClientError> {
        for attempt in 0..2 {
            match self.up(Duration::from_secs(3)).request(op, fields.clone()) {
                Err(ClientError::Closed) if attempt == 0 && !self.is_closing() => {}
                other => return other,
            }
        }
        Err(ClientError::Closed)
    }
}
