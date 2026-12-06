//! Provider availability, temporary texts, the schedule, and recovery of model folders.
#![cfg(unix)]

mod common;

use std::fs;
use std::time::Duration;

use common::*;
use grayling_learn::personal::{recover_personal, swap_in};
use grayling_learn::{Layout, Provider};
use grayling_protocol::messages::*;

fn some(n: u64) -> Behavior {
    lines((0..n).map(|i| user(T0 - 100_000 + i, "a message")).collect())
}

#[test]
fn a_provider_that_errors_fails_the_run_with_its_name_and_the_next_check_tries_again() {
    let w = World::new();
    w.provider(1, "hydor", Behavior::Error("the database is locked".into()));
    w.learn_to_end();
    let s = w.status();
    assert_eq!(s.state, TrainState::Failed);
    assert_eq!(s.detail.as_deref(), Some("Hydor could not give its texts: the database is locked"));
    assert_eq!(w.runs().len(), 0);
    assert!(!w.layout.texts().exists());
    assert_eq!(w.learner_state().attempt, 0, "not an attempt: the schedule does not move");
    // The next check, once it is quiet and due, tries again.
    w.provider(1, "hydor", some(4));
    let far = T0 + 24 * 3_600_000;
    w.clock.set(far);
    assert!(w.learner.check(far), "due, quiet, with the memory and every client here");
    w.end();
    assert_eq!(w.runs().len(), 1);
    assert!(w.has_model());
    assert_eq!(w.hooks.events.lock().unwrap().len(), 2);
}

#[test]
fn a_provider_that_goes_away_fails_the_run_whichever_way_it_goes() {
    let w = World::new();
    // The host could not even send.
    w.provider(1, "hydor", Behavior::Vanish);
    w.learn_to_end();
    assert_eq!(w.status().detail.as_deref(), Some("Hydor could not give its texts: it went away"));
    // It was asked, and then its connection ended.
    w.provider(1, "hydor", Behavior::Disappear);
    w.learn_to_end();
    assert_eq!(w.status().detail.as_deref(), Some("Hydor could not give its texts: it went away"));
    assert_eq!(w.state(), TrainState::Failed);
    // It never answers: ten minutes at most (shortened here).
    let w = World::with(|t| t.texts_wait = Duration::from_millis(300));
    w.provider(1, "hydor", Behavior::Silent);
    let t0 = std::time::Instant::now();
    w.learn_to_end();
    assert!(t0.elapsed() < Duration::from_secs(3));
    assert_eq!(w.status().detail.as_deref(), Some("Hydor could not give its texts: it did not answer in time"));
    assert!(!w.layout.texts().exists());
    let parts: Vec<_> = fs::read_dir(w.layout.work()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert!(parts.iter().all(|n| !n.starts_with("texts")), "{parts:?}");
    assert_eq!(w.runs().len(), 0);
}

#[test]
fn texts_from_several_providers_are_joined_into_one_private_file_and_the_counts_add_up() {
    let w = World::new();
    w.provider(1, "hydor", some(3));
    w.provider(2, "desktop", some(4));
    w.flag("hold", true);
    w.learner.learn(LearnAction::Now).unwrap();
    w.wait_progress();
    let run = w.runs()[0].clone();
    assert_eq!(run.get("texts"), "7");
    assert_eq!(run.get("mode"), "600");
    assert_eq!(w.status().detail.as_deref(), Some("Learning from 7 texts"));
    let files: Vec<String> = w.hooks.events.lock().unwrap().iter().map(|e| e.file.clone()).collect();
    assert_eq!(files.len(), 2);
    assert_ne!(files[0], files[1], "each provider has a file of its own");
    w.flag("hold", false);
    w.end();
    assert!(!w.layout.texts().exists());
}

#[test]
fn manual_learning_continues_when_a_recent_provider_is_offline() {
    let w = World::new();
    w.provider(1, "hydor", some(3));
    w.provider(2, "desktop", some(4));
    w.learner.disconnected(1);
    w.learner.learn(LearnAction::Now).unwrap();
    w.end();
    assert_eq!(w.runs().len(), 1);
    assert_eq!(w.runs()[0].get("texts"), "4");
}

#[test]
fn scheduled_learning_continues_when_a_recent_provider_is_offline() {
    let w = World::new();
    w.provider(1, "hydor", some(3));
    w.learner.disconnected(1);
    let far = T0 + 24 * 3_600_000;
    w.clock.set(far);
    assert!(!w.learner.check(far), "an empty check must leave learning due");
    w.provider(2, "desktop", some(4));
    assert!(w.learner.check(far));
    w.end();
    assert_eq!(w.runs()[0].get("texts"), "4");
}

#[test]
fn returning_provider_history_is_new_again_after_an_offline_run() {
    let w = World::new();
    w.provider(1, "hydor", some(3));
    w.provider(2, "desktop", some(4));
    w.learn_to_end();
    w.learner.disconnected(1);
    w.clock.advance(1000);
    w.provider(2, "desktop", lines(vec![user(T0 + 500, "new desktop text")]));
    w.learn_to_end();
    assert_eq!(w.runs().len(), 2);
    w.clock.advance(1000);
    w.provider(1, "hydor", some(3));
    w.learn_to_end();
    assert_eq!(w.runs().len(), 3);
    assert_eq!(w.runs()[2].get("texts"), "4");
    let events = w.hooks.events.lock().unwrap();
    assert_eq!(events[events.len() - 1].fresh_since, 0);
}

#[test]
fn a_source_that_previously_exported_no_texts_can_contribute_older_history() {
    let w = World::new();
    w.provider(1, "hydor", some(0));
    w.provider(2, "desktop", some(4));
    w.learn_to_end();
    w.clock.advance(1000);
    w.provider(1, "hydor", some(3));
    w.learn_to_end();
    assert_eq!(w.runs().len(), 2);
    assert_eq!(w.runs()[1].get("texts"), "7");
}

#[test]
fn failed_and_silent_providers_do_not_block_a_successful_provider() {
    for behavior in [Behavior::Error("locked".into()), Behavior::Vanish, Behavior::Disappear, Behavior::Silent] {
        let w = World::with(|t| t.texts_wait = Duration::from_millis(100));
        w.provider(1, "hydor", behavior);
        w.provider(2, "desktop", some(4));
        w.learn_to_end();
        assert_eq!(w.runs().len(), 1);
        assert_eq!(w.runs()[0].get("texts"), "4");
        assert!(!w.layout.texts().exists());
    }
}

#[test]
fn unavailable_or_unchanged_sources_preserve_the_existing_model() {
    let w = World::new();
    w.provider(1, "desktop", some(4));
    w.learn_to_end();
    let state = fs::read(w.layout.personal().join("state.json")).unwrap();
    w.clock.advance(1000);
    w.learn_to_end();
    assert_eq!(w.runs().len(), 1);
    assert_eq!(fs::read(w.layout.personal().join("state.json")).unwrap(), state);
    w.provider(1, "desktop", Behavior::Error("locked".into()));
    w.learn_to_end();
    assert_eq!(w.status().detail.as_deref(), Some("Desktop could not give its texts: locked"));
    assert_eq!(fs::read(w.layout.personal().join("state.json")).unwrap(), state);
}

#[test]
fn legacy_model_without_provider_metadata_uses_its_global_cutoff() {
    let w = World::new();
    w.provider(1, "desktop", some(4));
    w.learn_to_end();
    let path = w.layout.personal().join("state.json");
    let mut state: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    state.as_object_mut().unwrap().remove("providers");
    fs::write(&path, state.to_string()).unwrap();
    w.clock.advance(1000);
    w.learn_to_end();
    assert_eq!(w.runs().len(), 1);
    assert_eq!(w.hooks.events.lock().unwrap().last().unwrap().fresh_since, T0);
}

#[test]
fn resumed_run_collects_only_live_sources_and_changes_the_corpus() {
    let w = World::new();
    w.provider(1, "hydor", some(3));
    w.provider(2, "desktop", some(4));
    w.flag("hold", true);
    w.learner.learn(LearnAction::Now).unwrap();
    w.wait_progress();
    let first = w.runs()[0].clone();
    w.learner.learn(LearnAction::Pause).unwrap();
    w.end();
    w.learner.disconnected(1);
    w.flag("hold", false);
    w.learn_to_end();
    let runs = w.runs();
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[1].get("texts"), "4");
    assert_ne!(runs[1].get("sha"), first.get("sha"));
    assert!(!w.layout.texts().exists());
}

// ---- the schedule --------------------------------------------------------------------------------------------------------------

#[test]
fn the_schedule_waits_for_the_gap_and_for_a_quiet_ten_minutes() {
    let w = World::new();
    w.provider(1, "hydor", some(3));
    w.learn_to_end();
    let now = T0;
    let s = w.status();
    assert_eq!(s.state, TrainState::Waiting);
    assert!(s.next.unwrap() >= now);
    // The last run was a moment ago: not due for 20 hours.
    assert!(!w.learner.train_due(now));
    assert!(!w.learner.train_due(now + 19 * 3_600_000));
    // After the gap it is due when nothing was typed for ten minutes, not while someone types.
    let quiet = now + 21 * 3_600_000;
    w.learner.provide(1, Provider::new("hydor", ""), Provide { on: true, typed_at: quiet - 5 * 60_000 });
    assert!(!w.learner.train_due(quiet), "typed five minutes ago");
    assert!(w.learner.train_due(quiet + 6 * 60_000), "quiet for eleven minutes");
    assert!(!w.learner.train_due(quiet + 4 * 60_000 + 59_000), "just under ten minutes");
    assert!(w.learner.train_due(quiet + 5 * 60_000), "exactly ten minutes");
    // The host's own requests count too.
    w.hooks.last_request.store(quiet + 3 * 60_000, std::sync::atomic::Ordering::SeqCst);
    assert!(!w.learner.train_due(quiet + 6 * 60_000), "a suggestion was asked for three minutes before");
    assert!(w.learner.train_due(quiet + 13 * 60_000));
    // The request clock a host can bump does the same.
    w.hooks.last_request.store(0, std::sync::atomic::Ordering::SeqCst);
    w.learner.request_clock().store(quiet + 5 * 60_000, std::sync::atomic::Ordering::SeqCst);
    assert!(!w.learner.train_due(quiet + 6 * 60_000));
    // Weekly waits longer; manual never starts by itself.
    w.learner.request_clock().store(0, std::sync::atomic::Ordering::SeqCst);
    w.settings(|s| s.schedule = Schedule::Weekly);
    assert!(!w.learner.train_due(quiet + 6 * 60_000), "weekly waits longer");
    assert!(w.learner.train_due(now + 165 * 3_600_000 + 11 * 60_000));
    w.settings(|s| s.schedule = Schedule::Manual);
    assert!(!w.learner.train_due(quiet + 400 * 3_600_000), "manual never starts by itself");
    assert_eq!(w.status().next, None);
    assert_eq!(w.state(), TrainState::Idle);
}

#[test]
fn nothing_is_promised_before_word_suggestions_are_used_or_the_small_model_is_set_up() {
    let w = World::new();
    *w.hooks.used_at.lock().unwrap() = None;
    assert_eq!(w.state(), TrainState::Idle);
    assert!(!w.learner.train_due(T0 + 400 * 3_600_000));
    *w.hooks.used_at.lock().unwrap() = Some(1);
    assert_eq!(w.state(), TrainState::Waiting);
    *w.hooks.release.lock().unwrap() = Err("not yet".into());
    assert_eq!(w.state(), TrainState::Idle);
    assert!(!w.learner.check(T0 + 400 * 3_600_000));
    *w.hooks.release.lock().unwrap() = Ok(grayling_learn::Release { dir: w.release.clone(), base: "base-1".into() });
    assert!(w.status().next.is_some());
}

#[test]
fn learn_now_needs_the_free_memory_a_scheduled_run_needs() {
    let w = World::new();
    w.provider(1, "hydor", some(3));
    *w.hooks.memory_mb.lock().unwrap() = Some(1536);
    let e = w.learner.learn(LearnAction::Now).unwrap_err();
    assert_eq!(e, "Learning needs about 3 GB of free memory, and 1.5 GB are free now: close some programs and try again");
    assert_eq!(w.runs().len(), 0);
    *w.hooks.memory_mb.lock().unwrap() = Some(3072);
    w.learner.learn(LearnAction::Now).unwrap();
    w.end();
    assert_eq!(w.runs().len(), 1);
}

#[test]
fn the_check_needs_three_gigabytes_free_and_starts_a_run_when_all_is_well() {
    let w = World::new();
    w.provider(1, "hydor", some(3));
    let far = T0 + 40 * 24 * 3_600_000;
    w.clock.set(far);
    *w.hooks.memory_mb.lock().unwrap() = Some(3071);
    assert!(!w.learner.check(far), "3071 MB free is too little");
    assert_eq!(w.runs().len(), 0);
    *w.hooks.memory_mb.lock().unwrap() = Some(3072);
    assert!(w.learner.check(far));
    w.end();
    assert_eq!(w.runs().len(), 1);
    // A memory that cannot be told does not stop it.
    *w.hooks.memory_mb.lock().unwrap() = None;
    w.clock.advance(40 * 24 * 3_600_000);
    w.provider(1, "hydor", lines(vec![user(w.clock.at() - 20 * 60_000, "newer")]));
    assert!(w.learner.check(w.clock.at()));
    w.end();
    assert_eq!(w.runs().len(), 2);
    // A run going is not started twice, learning off starts nothing.
    w.clock.advance(40 * 24 * 3_600_000);
    w.settings(|s| s.personalise = false);
    assert!(!w.learner.check(w.clock.at()));
}

#[test]
fn the_check_thread_starts_a_run_by_itself() {
    let mut w = World::with(|t| {
        t.check_first = Duration::from_millis(50);
        t.check_every = Duration::from_millis(50);
    });
    w.clock.set(T0 + 40 * 24 * 3_600_000);
    w.restart();
    w.provider(1, "hydor", some(3));
    until("the scheduled run", || (!w.runs().is_empty()).then_some(()));
    w.end();
    assert!(w.has_model());
}

// ---- the folders ---------------------------------------------------------------------------------------------------------------

fn model(d: &std::path::Path, at: Option<u64>) {
    fs::create_dir_all(d).unwrap();
    fs::write(d.join("model.safetensors"), "w").unwrap();
    fs::write(d.join("config.json"), "{}").unwrap();
    if let Some(at) = at {
        fs::write(d.join("state.json"), format!("{{\"trainedAt\": {at}, \"since\": {at}}}")).unwrap();
    }
}

fn trained_at(l: &Layout) -> u64 {
    let v: serde_json::Value = serde_json::from_slice(&fs::read(l.personal().join("state.json")).unwrap()).unwrap();
    v["trainedAt"].as_u64().unwrap()
}

#[test]
fn a_swap_that_a_crash_cut_short_is_finished_or_undone_and_the_new_model_is_private() {
    let d = tempfile::tempdir().unwrap();
    let l = Layout::new(d.path());
    let clear = || [l.personal(), l.next(), l.prev()].iter().for_each(|p| drop(fs::remove_dir_all(p)));
    // Cut after the old one moved aside, before the new one came: the old one comes back.
    model(&l.prev(), Some(1));
    recover_personal(&l);
    assert_eq!(trained_at(&l), 1);
    assert!(!l.prev().exists());
    clear();
    // The new one is whole: it takes the place.
    model(&l.next(), Some(2));
    recover_personal(&l);
    assert_eq!(trained_at(&l), 2, "the new one is whole: it takes the place");
    assert_eq!(mode(&l.personal()), 0o700);
    assert_eq!(mode(&l.personal().join("model.safetensors")), 0o600);
    clear();
    // Cut before the swap began: it is made.
    model(&l.personal(), Some(1));
    model(&l.next(), Some(2));
    recover_personal(&l);
    assert_eq!(trained_at(&l), 2);
    assert!(!l.next().exists() && !l.prev().exists());
    clear();
    // A new model that is not whole is not used.
    model(&l.personal(), Some(1));
    model(&l.next(), None);
    recover_personal(&l);
    assert_eq!(trained_at(&l), 1);
    assert!(!l.next().exists());
    clear();
    // An old one left behind goes.
    model(&l.personal(), Some(3));
    model(&l.prev(), Some(1));
    recover_personal(&l);
    assert_eq!(trained_at(&l), 3);
    assert!(!l.prev().exists(), "an old one left behind goes");
    clear();
    // Both halves: next whole and prev present with no personal (cut between the renames): the new one wins, prev goes.
    model(&l.prev(), Some(1));
    model(&l.next(), Some(2));
    recover_personal(&l);
    assert_eq!(trained_at(&l), 2);
    assert!(!l.prev().exists() && !l.next().exists());
    clear();
    // A swap with nothing to replace.
    model(&l.next(), Some(5));
    swap_in(&l).unwrap();
    assert_eq!(trained_at(&l), 5);
}

#[test]
fn a_crash_between_the_renames_of_a_real_run_is_recovered_when_the_host_starts_again() {
    let mut w = World::new();
    w.provider(1, "hydor", some(3));
    w.learn_to_end();
    assert_eq!(trained_at(&w.layout), T0);
    // As if the next run was cut after the old model moved aside and before the new one came in.
    fs::rename(w.layout.personal(), w.layout.prev()).unwrap();
    model(&w.layout.next(), None);
    w.restart();
    assert_eq!(trained_at(&w.layout), T0, "the old model came back (the new one was not whole)");
    assert!(!w.layout.next().exists() && !w.layout.prev().exists());
}

#[test]
fn the_scripts_are_written_once_into_a_folder_named_by_what_they_are_and_old_ones_go() {
    let d = tempfile::tempdir().unwrap();
    let a = grayling_learn::scripts::ensure(d.path()).unwrap();
    assert!(a.ends_with("train.py") && a.parent().unwrap().file_name().unwrap().to_string_lossy().starts_with("py-"));
    for (name, content) in grayling_learn::scripts::FILES {
        assert_eq!(&fs::read_to_string(a.parent().unwrap().join(name)).unwrap(), content, "{name}");
    }
    let stamp = fs::metadata(&a).unwrap().modified().unwrap();
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(grayling_learn::scripts::ensure(d.path()).unwrap(), a);
    assert_eq!(fs::metadata(&a).unwrap().modified().unwrap(), stamp, "written when missing, not again");
    // A cut-short write is made whole; other programs' folders go.
    fs::remove_file(a.parent().unwrap().join("grayling_train/model.py")).unwrap();
    fs::create_dir_all(d.path().join("py-0123456789ab")).unwrap();
    grayling_learn::scripts::remove_stale(d.path());
    assert!(!d.path().join("py-0123456789ab").exists());
    grayling_learn::scripts::ensure(d.path()).unwrap();
    assert!(a.parent().unwrap().join("grayling_train/model.py").exists());
    // It is what `python -I` can run from anywhere: the launcher puts its own folder on the path.
    assert!(grayling_learn::scripts::FILES[0].1.contains("sys.path.insert"));
}
