//! When the app looks for a newer version, downloads it and installs it (docs/desktop.md, "Updates"). Only the plan is here, and it is pure: the
//! times are passed in (milliseconds on any clock that only goes forward), so that the tests never wait. The app (`apps/desktop`) does what the plan
//! says and tells it what came of it.
//!
//! * A look a minute after the start, then every four hours ([`CHECK_EVERY_MS`]).
//! * A newer version is downloaded at once.
//! * It is installed (and the app starts again) when nobody has typed for five minutes ([`QUIET_MS`]) and no window of the app is in use.
//!   "Typed" is what the loop knows: the text of a box changed ([`crate::Handle::last_change`]). The app starting counts as a moment of use, so a
//!   copy that was started at sign-in does not install in the first minutes.
//! * Nothing is done while the person has turned it off (`check_updates`).
//! * What failed is tried again after [`RETRY_MS`], not at once.

use crate::clock::Millis;

/// A minute after the start.
pub const FIRST_CHECK_MS: Millis = 60 * 1000;
/// How long between two looks: the one constant of the schedule.
pub const CHECK_EVERY_MS: Millis = 4 * 3600 * 1000;
/// How long nobody must have typed before a new version is installed.
pub const QUIET_MS: Millis = 5 * 60 * 1000;
/// How long before what failed (a look, a download, an installation) is tried again.
pub const RETRY_MS: Millis = 15 * 60 * 1000;

/// The three times of a plan; the tests of the update run the app with short ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timing {
    pub first: Millis,
    pub every: Millis,
    pub quiet: Millis,
}

impl Default for Timing {
    fn default() -> Self {
        Timing { first: FIRST_CHECK_MS, every: CHECK_EVERY_MS, quiet: QUIET_MS }
    }
}

/// What to do now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Job {
    Nothing,
    /// Look for a newer version ([`Plan::checked`], [`Plan::check_failed`] say how it went).
    Check,
    /// Download the one that was found ([`Plan::downloaded`]).
    Download,
    /// Install it and start again ([`Plan::install_failed`], when it did not end the app).
    Install,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// Nothing found: the next look is due at `next_check`.
    Idle,
    /// A newer version was found and is to be downloaded.
    Found,
    /// It is downloaded and waits for a quiet moment.
    Ready,
}

#[derive(Debug, Clone)]
pub struct Plan {
    timing: Timing,
    next_check: Millis,
    last_active: Millis,
    stage: Stage,
}

impl Plan {
    /// A plan for an app that started at `now`.
    pub fn new(timing: Timing, now: Millis) -> Plan {
        Plan { timing, next_check: now.saturating_add(timing.first), last_active: now, stage: Stage::Idle }
    }

    /// Somebody used the computer (typed) at `at`.
    pub fn active(&mut self, at: Millis) {
        self.last_active = self.last_active.max(at);
    }

    /// What to do at `now`. `on` is the setting `check_updates`; `in_use` says that a window of the app is open and in use.
    pub fn next(&self, now: Millis, on: bool, in_use: bool) -> Job {
        if !on {
            return Job::Nothing;
        }
        match self.stage {
            Stage::Idle if now >= self.next_check => Job::Check,
            Stage::Found => Job::Download,
            Stage::Ready if self.quiet(now) && !in_use => Job::Install,
            _ => Job::Nothing,
        }
    }

    /// Whether nobody has typed for the quiet time.
    pub fn quiet(&self, now: Millis) -> bool {
        now >= self.last_active.saturating_add(self.timing.quiet)
    }

    /// The look ended: a newer version was found or not. (A copy that already waits for its quiet moment goes on waiting.)
    pub fn checked(&mut self, now: Millis, found: bool) {
        self.next_check = now.saturating_add(self.timing.every);
        self.stage = if found { Stage::Found } else { Stage::Idle };
    }

    /// The look did not work (no network is the usual cause).
    pub fn check_failed(&mut self, now: Millis) {
        self.next_check = now.saturating_add(RETRY_MS.min(self.timing.every));
        self.stage = Stage::Idle;
    }

    /// The download ended.
    pub fn downloaded(&mut self, now: Millis, ok: bool) {
        if ok {
            self.stage = Stage::Ready;
        } else {
            self.check_failed(now);
        }
    }

    /// The installation did not end the app.
    pub fn install_failed(&mut self, now: Millis) {
        self.check_failed(now);
    }

    /// Whether a version waits for the quiet moment.
    pub fn waiting(&self) -> bool {
        self.stage == Stage::Ready
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: Millis = 60_000;
    const HOUR: Millis = 60 * MIN;

    fn plan() -> Plan {
        Plan::new(Timing::default(), 0)
    }

    #[test]
    fn the_first_look_is_a_minute_after_the_start_and_then_every_four_hours() {
        let mut p = plan();
        assert_eq!(p.next(MIN - 1, true, false), Job::Nothing);
        assert_eq!(p.next(MIN, true, false), Job::Check);
        p.checked(MIN, false);
        assert_eq!(p.next(MIN + 4 * HOUR - 1, true, false), Job::Nothing);
        assert_eq!(p.next(MIN + 4 * HOUR, true, false), Job::Check);
        p.checked(MIN + 4 * HOUR + 7, false);
        assert_eq!(p.next(MIN + 8 * HOUR, true, false), Job::Nothing);
        assert_eq!(p.next(MIN + 8 * HOUR + 7, true, false), Job::Check);
        assert_eq!(CHECK_EVERY_MS, 4 * HOUR);
    }

    #[test]
    fn nothing_is_done_while_it_is_turned_off_and_all_is_done_when_it_is_turned_on_again() {
        let mut p = plan();
        assert_eq!(p.next(10 * HOUR, false, false), Job::Nothing);
        assert_eq!(p.next(10 * HOUR, true, false), Job::Check);
        p.checked(10 * HOUR, true);
        assert_eq!(p.next(10 * HOUR, false, false), Job::Nothing);
        assert_eq!(p.next(10 * HOUR, true, false), Job::Download);
    }

    #[test]
    fn what_is_found_is_downloaded_at_once_and_installed_after_five_quiet_minutes() {
        let mut p = plan();
        p.checked(MIN, true);
        assert_eq!(p.next(MIN, true, false), Job::Download);
        p.downloaded(2 * MIN, true);
        assert!(p.waiting());
        // The app started at 0: that was a moment of use, and five minutes after it are not over.
        assert_eq!(p.next(5 * MIN - 1, true, false), Job::Nothing);
        assert_eq!(p.next(5 * MIN, true, false), Job::Install);
    }

    #[test]
    fn typing_puts_the_wait_off_each_time_and_a_pause_of_five_minutes_ends_it() {
        let mut p = plan();
        p.checked(MIN, true);
        p.downloaded(MIN, true);
        for t in [6, 9, 12] {
            p.active(t * MIN);
            assert_eq!(p.next(t * MIN + 5 * MIN - 1, true, false), Job::Nothing, "typed at {t} min");
        }
        assert_eq!(p.next(17 * MIN, true, false), Job::Install);
        // An older moment never moves it back.
        p.active(MIN);
        assert_eq!(p.next(17 * MIN, true, false), Job::Install);
    }

    #[test]
    fn a_window_in_use_stops_the_installation_however_quiet_it_is() {
        let mut p = plan();
        p.checked(0, true);
        p.downloaded(0, true);
        assert_eq!(p.next(HOUR, true, true), Job::Nothing);
        assert_eq!(p.next(HOUR, true, false), Job::Install);
        assert_eq!(p.next(HOUR, false, false), Job::Nothing);
    }

    #[test]
    fn what_failed_is_tried_again_after_a_while_not_at_once() {
        let mut p = plan();
        p.check_failed(MIN);
        assert_eq!(p.next(MIN + RETRY_MS - 1, true, false), Job::Nothing);
        assert_eq!(p.next(MIN + RETRY_MS, true, false), Job::Check);
        p.checked(MIN + RETRY_MS, true);
        p.downloaded(MIN + RETRY_MS, false);
        assert!(!p.waiting());
        assert_eq!(p.next(MIN + RETRY_MS + 1, true, false), Job::Nothing);
        assert_eq!(p.next(MIN + 2 * RETRY_MS, true, false), Job::Check);
        p.checked(MIN + 2 * RETRY_MS, true);
        p.downloaded(MIN + 2 * RETRY_MS, true);
        assert_eq!(p.next(HOUR, true, false), Job::Install);
        p.install_failed(HOUR);
        assert_eq!(p.next(HOUR + 1, true, false), Job::Nothing);
        assert_eq!(p.next(HOUR + RETRY_MS, true, false), Job::Check);
    }

    #[test]
    fn short_times_for_the_tests_of_the_app() {
        let mut p = Plan::new(Timing { first: 3_000, every: 30_000, quiet: 6_000 }, 1_000);
        assert_eq!(p.next(3_999, true, false), Job::Nothing);
        assert_eq!(p.next(4_000, true, false), Job::Check);
        p.checked(4_000, true);
        p.downloaded(5_000, true);
        assert_eq!(p.next(6_999, true, false), Job::Nothing);
        assert_eq!(p.next(7_000, true, false), Job::Install);
    }
}
