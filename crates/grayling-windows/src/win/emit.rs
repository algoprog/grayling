//! Where events from every thread (UI Automation's callbacks, WinEvents, the session notifications) are merged on their way to the loop.
//!
//! [`Emitter::post`] may be called from any thread, as often as wanted: the events wait in a [`Pending`], and one flush is asked of the
//! hub thread (a short timer), which tells the loop what is there once. The loop merges as well, but this keeps the channel quiet.

use crate::geom::Pending;
use grayling_app::system::Event;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

/// Asks the hub thread to flush (after a short timer).
pub const WM_FLUSH: u32 = WM_APP + 2;

#[derive(Default)]
struct State {
    pending: Pending,
    scheduled: bool,
}

struct Shared {
    state: Mutex<State>,
    tx: Mutex<Option<Sender<Event>>>,
    hub: AtomicIsize,
}

/// Clones are the same emitter.
#[derive(Clone)]
pub struct Emitter(Arc<Shared>);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

impl Emitter {
    pub fn new() -> Emitter {
        Emitter(Arc::new(Shared { state: Mutex::new(State::default()), tx: Mutex::new(None), hub: AtomicIsize::new(0) }))
    }

    pub fn set_sender(&self, tx: Sender<Event>) {
        *lock(&self.0.tx) = Some(tx);
    }

    /// The window of the hub thread that flushes (0: none, flush at once).
    pub fn set_hub(&self, hwnd: isize) {
        self.0.hub.store(hwnd, Ordering::SeqCst);
    }

    /// An event from any thread.
    pub fn post(&self, e: Event) {
        crate::win::perf::EVENTS.hit();
        // The hub is told of every event, not only the first of a burst: it waits until the burst is over (hub.rs, FLUSH_MS).
        {
            let mut s = lock(&self.0.state);
            s.pending.push(e);
            s.scheduled = true;
        }
        let hub = self.0.hub.load(Ordering::SeqCst);
        // SAFETY: PostMessageW with a window handle and plain integers; a window that is gone makes it fail, and then we flush here.
        let posted = hub != 0 && unsafe { PostMessageW(Some(HWND(hub as *mut _)), WM_FLUSH, WPARAM(0), LPARAM(0)).is_ok() };
        if !posted {
            self.flush();
        }
    }

    /// Tells the loop what waits.
    pub fn flush(&self) {
        let events = {
            let mut s = lock(&self.0.state);
            s.scheduled = false;
            s.pending.take()
        };
        if events.is_empty() {
            return;
        }
        if let Some(tx) = lock(&self.0.tx).as_ref() {
            for e in events {
                let _ = tx.send(e);
            }
        }
    }

    /// An event that is never merged (a key).
    pub fn send_now(&self, e: Event) {
        if let Some(tx) = lock(&self.0.tx).as_ref() {
            let _ = tx.send(e);
        }
    }
}

impl Default for Emitter {
    fn default() -> Self {
        Emitter::new()
    }
}
