//! Time, passed in. Nothing in this crate reads the clock but through a [`Clock`], so that tests never sleep.

use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// Milliseconds on the monotonic clock of a [`Clock`] (only goes forward; zero is when the clock was made).
pub type Millis = u64;

/// Two clocks: a monotonic one for the loop's timers, and the wall clock for what has a date (a pause that ends at a time, the month a bag
/// is kept in).
pub trait Clock: Send + Sync {
    /// Milliseconds since this clock began; never goes back.
    fn mono(&self) -> Millis;
    /// Milliseconds since 1970.
    fn wall(&self) -> u64;
}

/// The computer's clocks.
#[derive(Debug, Clone, Copy)]
pub struct SystemClock {
    start: Instant,
}

impl SystemClock {
    pub fn new() -> SystemClock {
        SystemClock { start: Instant::now() }
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        SystemClock::new()
    }
}

impl Clock for SystemClock {
    fn mono(&self) -> Millis {
        self.start.elapsed().as_millis() as Millis
    }

    fn wall(&self) -> u64 {
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
    }
}

// ---- calendar arithmetic (UTC), so that no date crate is needed ----

/// Days since 1970-01-01 of a civil date (Howard Hinnant's algorithm).
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The civil date (year, month 1–12, day 1–31) of a day count since 1970-01-01.
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// A month, as the settings list them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Month {
    pub year: i32,
    /// 1–12
    pub month: u8,
}

impl Month {
    /// The month a time (ms since 1970) is in, in UTC.
    pub fn of(ms: u64) -> Month {
        let (y, m, _) = civil_from_days((ms / 86_400_000) as i64);
        Month { year: y as i32, month: m as u8 }
    }

    /// The first instant of the month, in ms since 1970.
    pub fn start_ms(self) -> u64 {
        (days_from_civil(self.year as i64, self.month as u32, 1).max(0) as u64) * 86_400_000
    }
}

impl std::fmt::Display for Month {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:04}-{:02}", self.year, self.month)
    }
}
