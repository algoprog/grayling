//! How the app's main thread is reached. AppKit (the overlay's panels), Carbon hotkeys and `NSWorkspace` notifications belong to the main
//! thread; the loop and the Accessibility thread are other threads. In the Tauri app and in the test harness alike, the main thread is the
//! one that runs `NSApplication`'s run loop, and the main dispatch queue is drained by it: so work is handed over with the main queue.
//!
//! Nothing here blocks for good: a caller that needs an answer waits with a time limit, because the main thread may be waiting for the
//! caller (a shutdown that joins the loop's thread) and `dispatch_sync` would then never come back.

use dispatch2::DispatchQueue;
use objc2::MainThreadMarker;
use std::sync::mpsc;
use std::time::Duration;

/// Namespace for the main-thread helpers.
pub struct MainThread;

impl MainThread {
    /// Whether the caller is the main thread.
    pub fn is_main() -> bool {
        MainThreadMarker::new().is_some()
    }

    /// Runs `f` on the main thread soon, and does not wait. On the main thread itself it is queued as well (so that nothing that holds a
    /// borrow of the overlay can be re-entered).
    pub fn post(f: impl FnOnce(MainThreadMarker) + Send + 'static) {
        DispatchQueue::main().exec_async(move || {
            // SAFETY of the marker: the main queue runs its work on the main thread.
            if let Some(mtm) = MainThreadMarker::new() {
                f(mtm);
            }
        });
    }

    /// Runs `f` on the main thread and returns its result; on the main thread it runs at once. When the main thread does not get to it within
    /// `limit` (it is busy, or not running its run loop, or waiting for us), `None`; `f` then still runs when the main thread gets to it.
    pub fn run<R: Send + 'static>(limit: Duration, f: impl FnOnce(MainThreadMarker) -> R + Send + 'static) -> Option<R> {
        if let Some(mtm) = MainThreadMarker::new() {
            return Some(f(mtm));
        }
        let (tx, rx) = mpsc::channel();
        MainThread::post(move |mtm| {
            let _ = tx.send(f(mtm));
        });
        rx.recv_timeout(limit).ok()
    }
}
