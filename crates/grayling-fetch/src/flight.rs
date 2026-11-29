//! One at a time per thing: a second call for what is being made waits for the first and gets its result (and hears its detail lines).

use crate::setup::{Cancel, Report, SetupError};
use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

pub(crate) type Flights = Arc<Mutex<HashMap<String, Arc<Flight>>>>;

#[derive(Default)]
struct State {
    result: Option<Result<(), SetupError>>,
    listeners: Vec<Report>,
    last: Option<String>,
}

#[derive(Default)]
pub(crate) struct Flight {
    state: Mutex<State>,
    cv: Condvar,
}

impl Flight {
    fn say(&self, detail: &str) {
        let listeners = {
            let mut s = self.state.lock().unwrap();
            if s.last.as_deref() == Some(detail) {
                return;
            }
            s.last = Some(detail.to_string());
            s.listeners.clone()
        };
        for l in listeners {
            l(detail);
        }
    }

    fn listen(&self, l: Report) {
        let last = {
            let mut s = self.state.lock().unwrap();
            s.listeners.push(l.clone());
            s.last.clone()
        };
        if let Some(last) = last {
            l(&last);
        }
    }
}

/// Ends the flight even when the work panics (the ones waiting for it would wait for ever).
struct Finish<'a> {
    flights: &'a Flights,
    key: &'a str,
    flight: Arc<Flight>,
    result: Option<Result<(), SetupError>>,
}

impl Drop for Finish<'_> {
    fn drop(&mut self) {
        let r = self.result.take().unwrap_or_else(|| Err(SetupError::failed("The set-up stopped unexpectedly")));
        let mut flights = self.flights.lock().unwrap();
        flights.remove(self.key);
        let mut s = self.flight.state.lock().unwrap();
        s.result = Some(r);
        self.flight.cv.notify_all();
    }
}

/// Runs `work` for `key`, or waits for the one that is running it. `report` hears the detail lines either way. A caller that
/// cancels stops waiting; the one that does the work stops it. When the work was stopped by its caller and the waiting ones did not
/// cancel, one of them does it again.
pub(crate) fn single(
    flights: &Flights,
    key: &str,
    report: Report,
    cancel: &Cancel,
    work: impl Fn(&Report) -> Result<(), SetupError>,
) -> Result<(), SetupError> {
    loop {
        if cancel.is_cancelled() {
            return Err(SetupError::Stopped);
        }
        let (flight, leader) = {
            let mut m = flights.lock().unwrap();
            match m.get(key) {
                Some(f) => (f.clone(), false),
                None => {
                    let f = Arc::new(Flight::default());
                    m.insert(key.to_string(), f.clone());
                    (f, true)
                }
            }
        };
        flight.listen(report.clone());
        if leader {
            let mut fin = Finish { flights, key, flight: flight.clone(), result: None };
            let said: Report = {
                let f = flight.clone();
                Arc::new(move |d: &str| f.say(d))
            };
            let r = work(&said);
            fin.result = Some(r.clone());
            return r;
        }
        let mut s = flight.state.lock().unwrap();
        loop {
            if let Some(r) = s.result.clone() {
                drop(s);
                if r == Err(SetupError::Stopped) && !cancel.is_cancelled() {
                    break; // the one that did the work was stopped, not this one: take its place
                }
                return r;
            }
            if cancel.is_cancelled() {
                return Err(SetupError::Stopped);
            }
            s = flight.cv.wait_timeout(s, Duration::from_millis(50)).unwrap().0;
        }
    }
}
