//! A whole life of learning with a fake trainer: a run, its progress, the swap, resume after a pause, stop, forget, failures,
//! the texts and what is deleted whatever happens. (Ports of the tests of Hydor's suggest-test.ts that cover train.ts.)
#![cfg(unix)]

mod common;

use std::fs;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use common::*;
use grayling_learn::{MAX_OWN_TOKENS, PersonalState, run_seed};
use grayling_protocol::messages::*;

fn texts_of(n: u64) -> Behavior {
    lines((0..n).map(|i| user(T0 - 100_000 + i, &format!("a message number {i}"))).collect())
}

fn personal_state(w: &World) -> PersonalState {
    serde_json::from_slice(&fs::read(w.layout.personal().join("state.json")).unwrap()).unwrap()
}

#[test]
fn a_run_reads_the_texts_learns_at_the_lowest_priority_and_puts_the_new_model_in() {
    let w = World::new();
    w.provider(
        1,
        "hydor",
        Behavior::Write(std::sync::Arc::new(std::sync::Mutex::new(
            (0..10)
                .map(|i| user(T0 - 100_000 + i, &format!("a message {i}")))
                .chain([
                    Line { kind: "agent", ts: T0 - 50_000, text: "a reply".into() },
                    Line { kind: "doc", ts: T0 - 40_000, text: "a doc".into() },
                    user(T0 + 5, "written after the run began"),
                ])
                .collect(),
        ))),
    );
    assert_eq!(w.state(), TrainState::Waiting);
    assert!(w.status().next.is_some());
    // The worker is up: it lets go of the model's files before the new one takes their place.
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let (s2, layout) = (seen.clone(), w.layout.clone());
    *w.hooks.on_unload.lock().unwrap() = Some(Box::new(move || {
        s2.lock().unwrap().push((layout.out().join("model.safetensors").exists(), layout.next().exists()));
    }));
    w.learn_to_end();
    let run = &w.wait_runs(1)[0];
    // The event the provider got.
    let ev = w.hooks.events.lock().unwrap()[0].clone();
    assert_eq!((ev.since, ev.until, ev.fresh_since), (0, T0, 0));
    assert!(ev.file.contains("texts-"), "{}", ev.file);
    assert!(!std::path::Path::new(&ev.file).exists(), "the part is deleted");
    // The run.
    assert_eq!(run.get("mode"), "600", "the texts are the owner's alone");
    assert_eq!(run.get("texts"), "12", "every text in the bounds was handed over (not the one written after)");
    assert_eq!(run.get("nice"), expected_nice(), "at the lowest priority");
    assert_eq!(run.arg("--threads"), "3");
    assert_eq!(run.get("omp"), "3");
    assert_eq!(run.arg("--device"), "cpu", "no graphics card here: the processor, said outright (not auto)");
    assert!(!run.has("--micro-tokens"), "the processor runs its batch in small pieces");
    assert_eq!(run.arg("--w-user"), "6");
    assert_eq!(run.arg("--base"), w.release.to_string_lossy());
    assert_eq!(run.arg("--init"), w.release.to_string_lossy(), "the first run starts from the small model");
    assert_eq!(run.arg("--replay-ratio"), "0.5");
    assert_eq!(run.arg("--holdout"), "0", "no hold-out: every message is learned from");
    assert_eq!(run.arg("--max-tokens"), MAX_OWN_TOKENS.to_string());
    assert_eq!(MAX_OWN_TOKENS, 4_000_000);
    assert_eq!(
        run.arg("--ctx-words"),
        grayling_protocol::CONTEXT_WORDS.to_string(),
        "the trainer cuts the text answered as the engine does"
    );
    assert_eq!(grayling::api::LoadOptions::default().context_words, grayling_protocol::CONTEXT_WORDS);
    assert_eq!(run.arg("--replay"), w.release.join("replay").to_string_lossy());
    assert_eq!(run.arg("--out"), w.layout.out().to_string_lossy());
    assert_eq!(run.arg("--lr"), "5e-4");
    assert_eq!(run.arg("--batch-tokens"), "4096");
    assert_eq!(run.arg("--epochs"), "1");
    // -I leaves out PYTHON* variables, so no bytecode (-B) and lines as they come (-u) are said outright.
    assert!(run.has("--resume") && run.argv()[..3] == ["-I", "-B", "-u"], "{:?}", run.argv());
    assert!(run.argv()[3].ends_with("/train.py") && run.argv()[3].contains("/learn/py-"), "{:?}", run.argv());
    assert_eq!(run.arg("--seed"), run_seed(T0).to_string());
    assert!(run.get("cwd").ends_with("personal/train"));
    // The trainer is tracked while it runs.
    assert_eq!(w.hooks.tracked.lock().unwrap().len(), 1);
    assert!(w.hooks.tracked.lock().unwrap()[0].1.ends_with("/train.py"));
    // The new model.
    let st = personal_state(&w);
    assert_eq!((st.tokens, st.since, st.base.as_deref()), (Some(1234), T0, Some("base-1")));
    assert_eq!(st.languages.unwrap()["eng_Latn"], 1000);
    assert_eq!(st.trained_at, T0);
    assert!(st.dev_nll.is_none(), "nothing was held out: no dev loss is kept");
    assert_eq!(seen.lock().unwrap().as_slice(), &[(true, false)], "the models let go while the new one waited in out/");
    assert!(w.layout.personal().join("model.safetensors").exists() && w.layout.personal().join("config.json").exists());
    assert!(
        !w.layout.personal().join("resume.pt").exists()
            && !w.layout.personal().join("state.pt").exists()
            && !w.layout.personal().join("a.part").exists(),
        "the resume state does not stay in the model"
    );
    assert!(!w.layout.next().exists() && !w.layout.prev().exists());
    assert!(!w.work().exists(), "the work folder went with the old folder");
    assert_eq!(mode(&w.layout.personal()), 0o700);
    for f in ["model.safetensors", "config.json", "state.json", "meta.json"] {
        assert_eq!(mode(&w.layout.personal().join(f)), 0o600, "{f}");
    }
    let log = w.hooks.log.lock().unwrap().clone();
    let at = |s: &str| log.iter().position(|l| l == s).unwrap();
    assert!(at("track") < at("untrack") && at("untrack") < at("unload") && at("unload") < at("personal"), "{log:?}");
    // Learning is not due for a while now, and the status says when the last run was.
    let s = w.status();
    assert_eq!((s.state, s.last_at), (TrainState::Waiting, Some(T0)));
    assert!(s.next.unwrap() >= T0 + 20 * 3_600_000);
    assert_eq!(s.device, None);
    assert_eq!(w.hooks.count("personal"), 1);
    assert!(fs::read_to_string(w.data.join("learn.json")).unwrap().contains("\"attempt\":1800000000000"));
    assert_eq!(mode(&w.data.join("learn.json")), 0o600);
}

#[test]
fn only_what_is_newer_counts_and_every_run_starts_again_from_the_published_model() {
    let w = World::new();
    let all = std::sync::Arc::new(std::sync::Mutex::new((0..10).map(|i| user(T0 - 100_000 + i, "old message")).collect::<Vec<_>>()));
    w.provider(1, "hydor", Behavior::Write(all.clone()));
    w.learn_to_end();
    assert_eq!(w.runs().len(), 1);
    // Nothing written since the last run's cut-off: nothing to do, and train.py did not run.
    w.clock.advance(1000);
    w.learn_to_end();
    assert_eq!(w.runs().len(), 1, "nothing new to learn from");
    let s = w.status();
    assert!(s.detail.as_deref().unwrap_or("").contains("Nothing new"), "{s:?}");
    assert_eq!(w.state(), TrainState::Waiting);
    // Something new: the run starts from the published model again (never the personal one) and reads all the writing.
    all.lock().unwrap().push(user(T0 + 500, "A brand new message after the first run"));
    w.clock.advance(1000);
    w.learn_to_end();
    let runs = w.runs();
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[1].arg("--init"), w.release.to_string_lossy(), "later runs start from the published model, not the personal one");
    assert_eq!(runs[1].get("texts"), "11", "all the writing again, with the one written since");
    let ev = w.hooks.events.lock().unwrap().last().unwrap().clone();
    assert_eq!(ev.fresh_since, T0, "what is new is what was written after the last cut-off");
    for k in ["--replay-ratio", "--holdout", "--max-tokens", "--lr"] {
        assert_eq!(runs[0].arg(k), runs[1].arg(k), "{k} is the same every run");
    }
    assert_ne!(run_seed(T0), run_seed(T0 + 24 * 3_600_000), "the next night draws other passages");
}

#[test]
fn progress_and_the_lines_of_the_status_while_it_runs() {
    let w = World::new();
    w.provider(1, "hydor", texts_of(5));
    w.flag("hold", true);
    w.learner.learn(LearnAction::Now).unwrap();
    assert_eq!(w.state(), TrainState::Running);
    w.wait_progress();
    let s = w.status();
    assert_eq!(s.state, TrainState::Running);
    assert_eq!(s.progress, Some(TrainProgress { done: 1, total: 2 }));
    assert_eq!(s.detail.as_deref(), Some("Learning from 5 texts"));
    assert_eq!(s.device, Some(Device { kind: "cpu".into(), name: None }));
    assert_eq!(s.started_at, Some(T0));
    assert!(s.next.is_none());
    assert!(w.learner.active());
    w.flag("hold", false);
    w.end();
    assert!(!w.learner.active());
    // One text reads "1 text".
    let w = World::new();
    w.provider(1, "hydor", texts_of(1));
    w.flag("hold", true);
    w.learner.learn(LearnAction::Now).unwrap();
    until("the line", || (w.status().detail.as_deref() == Some("Learning from 1 text")).then_some(()));
    w.flag("hold", false);
    w.end();
}

#[test]
fn exit_codes_and_failures_leave_no_texts() {
    let w = World::new();
    w.provider(1, "hydor", texts_of(5));
    for (name, state, detail) in
        [("fail", TrainState::Failed, "exit 1"), ("code2", TrainState::Failed, "exit 2"), ("nothing", TrainState::Waiting, "Nothing new")]
    {
        w.flag(name, true);
        let n = w.runs().len();
        w.learn_to_end();
        assert_eq!(w.runs().len(), n + 1, "{name}");
        let t = w.status();
        assert_eq!(t.state, state, "{name}: {t:?}");
        assert!(t.detail.as_deref().unwrap_or("").contains(detail), "{name}: {t:?}");
        assert!(!w.layout.texts().exists(), "{name}: no texts left");
        w.flag(name, false);
    }
    // The failure says what the trainer said last.
    w.flag("fail", true);
    w.learn_to_end();
    let d = w.status().detail.unwrap();
    assert_eq!(d, "Personalising stopped (exit 1): Traceback: boom ValueError: it broke");
    w.flag("fail", false);
    // 3 is "nothing to learn from": not tried again with the same texts (its work is dropped).
    w.flag("nothing", true);
    w.learn_to_end();
    assert!(!w.layout.job().exists() && !w.layout.out().exists());
    w.flag("nothing", false);
    assert!(!w.has_model());
}

#[test]
fn a_python_that_cannot_start_is_a_failure_that_says_so() {
    let w = World::new();
    w.provider(1, "hydor", texts_of(3));
    fs::remove_file(w.dir.path().join("fake-python")).unwrap();
    w.learn_to_end();
    let s = w.status();
    assert_eq!(s.state, TrainState::Failed);
    assert!(s.detail.unwrap().contains("No such file"));
    assert!(!w.layout.texts().exists());
}

#[test]
fn a_stopped_run_goes_on_with_the_same_texts_and_no_text_stays_behind() {
    let mut w = World::new();
    let all = std::sync::Arc::new(std::sync::Mutex::new((0..8).map(|i| user(T0 - 100_000 + i, "before the run")).collect::<Vec<_>>()));
    w.provider(1, "hydor", Behavior::Write(all.clone()));
    w.flag("hold", true);
    w.learner.learn(LearnAction::Now).unwrap();
    w.wait_progress();
    let first = w.runs()[0].clone();
    assert_eq!(first.get("sha").len(), 64, "the texts were read by the trainer");
    // Something is written while it runs, and the host ends (the run saves its place).
    all.lock().unwrap().push(user(T0 + 50, "written after the run began, which must wait for the next"));
    w.learner.stop();
    w.end();
    assert!(!w.layout.texts().exists(), "the texts do not stay behind a stopped run");
    assert!(w.layout.job().exists() && w.layout.out().exists(), "its resume state does");
    assert!(w.events_log().contains("termsaved"), "it was asked to save its place");
    // A host that starts again goes on with it.
    w.flag("hold", false);
    w.restart();
    w.provider(1, "hydor", Behavior::Write(all.clone()));
    w.clock.advance(5000);
    w.learn_to_end();
    let runs = w.runs();
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[1].get("sha"), first.get("sha"), "the same texts come back (what was written since is not in them)");
    assert_eq!(runs[1].get("texts"), first.get("texts"));
    assert_eq!(runs[1].get("had"), "1", "from its resume state");
    assert_eq!(runs[1].arg("--seed"), first.arg("--seed"), "and its seed");
    assert!(w.has_model());
    assert!(!w.layout.texts().exists() && !w.layout.job().exists());
    // The message that waited is in the next run.
    w.clock.advance(5000);
    w.learn_to_end();
    let runs = w.runs();
    assert_eq!(runs[2].get("texts"), "9", "all the writing again, with the one written since");
    assert_eq!(runs[2].arg("--init"), w.release.to_string_lossy());
}

#[test]
fn a_crash_leaves_no_texts_behind_even_with_the_resume_state_kept() {
    let mut w = World::new();
    fs::create_dir_all(w.layout.work().join("out")).unwrap();
    fs::write(w.layout.texts(), "the person's words\n").unwrap();
    fs::write(w.layout.work().join("texts-1-0.part"), "more of them\n").unwrap();
    fs::write(w.layout.job(), "{}").unwrap();
    w.restart();
    assert!(!w.layout.texts().exists() && !w.layout.work().join("texts-1-0.part").exists());
    assert!(w.layout.job().exists() && w.layout.work().join("out").exists());
}

#[test]
fn learning_turned_off_stops_a_run_and_what_it_left_goes_with_a_pause() {
    let w = World::new();
    w.provider(1, "hydor", texts_of(4));
    w.flag("hold", true);
    w.learner.learn(LearnAction::Now).unwrap();
    w.wait_progress();
    w.settings(|s| s.personalise = false);
    w.end();
    assert!(!w.layout.job().exists() && !w.layout.out().exists() && !w.work().exists(), "nothing of the run is left");
    assert_eq!(w.state(), TrainState::Idle);
    assert!(!w.has_model());
    assert!(w.learner.learn(LearnAction::Now).unwrap_err().contains("turned off"));
    // A pause goes with it.
    w.settings(|s| s.personalise = true);
    w.learner.learn(LearnAction::Now).unwrap();
    w.wait_progress();
    w.learner.learn(LearnAction::Pause).unwrap();
    w.end();
    assert_eq!(w.state(), TrainState::Paused);
    w.settings(|s| s.personalise = false);
    assert_ne!(w.state(), TrainState::Paused);
    assert!(!w.work().exists(), "and its work goes");
    assert!(w.learner.learn(LearnAction::Pause).is_err());
    w.flag("hold", false);
}

#[test]
fn forgetting_a_run_in_progress_puts_no_model_in_and_removes_the_personal_folder() {
    let w = World::new();
    w.provider(1, "hydor", texts_of(4));
    w.learn_to_end();
    assert!(w.has_model());
    w.flag("hold", true);
    w.clock.advance(1000);
    w.provider(
        1,
        "hydor",
        Behavior::Write(std::sync::Arc::new(std::sync::Mutex::new((0..4).map(|i| user(T0 + 500 + i, "new")).collect()))),
    );
    w.learner.learn(LearnAction::Now).unwrap();
    w.wait_progress();
    let before = w.hooks.count("personal");
    w.learner.learn(LearnAction::Forget).unwrap();
    w.flag("hold", false);
    w.end();
    until("the folder to go", || (!w.layout.personal().exists()).then_some(()));
    assert!(!w.layout.next().exists() && !w.layout.prev().exists());
    assert!(w.hooks.count("personal") > before, "the engine is told to go back to the small model");
    assert_eq!(w.hooks.count("unload"), 1, "the forgotten run did not put its model in");
    // And forgetting when nothing runs.
    w.learn_to_end();
    assert!(w.has_model());
    w.learner.learn(LearnAction::Forget).unwrap();
    assert!(!w.layout.personal().exists());
    assert!(w.status().last_at.is_none());
}

// ---- pause, resume and stop ----------------------------------------------------------------------------------------------

#[test]
fn pause_stops_where_it_is_holds_the_schedule_survives_a_restart_and_resume_goes_on_with_the_same_texts() {
    let mut w = World::new();
    let all = std::sync::Arc::new(std::sync::Mutex::new((0..6).map(|i| user(T0 - 100_000 + i, "before")).collect::<Vec<_>>()));
    w.provider(1, "hydor", Behavior::Write(all.clone()));
    let far = T0 + 40 * 24 * 3_600_000;
    assert!(w.learner.train_due(far), "due when nothing holds it");
    assert!(w.learner.learn(LearnAction::Pause).is_err(), "nothing is running");
    w.flag("hold", true);
    w.learner.learn(LearnAction::Now).unwrap();
    w.wait_progress();
    let first = w.runs()[0].clone();
    w.learner.learn(LearnAction::Pause).unwrap();
    let s = w.status();
    assert_eq!(s.state, TrainState::Paused, "paused at once, while the process is still ending");
    assert_eq!(s.progress, Some(TrainProgress { done: 1, total: 2 }));
    w.end();
    let s = w.status();
    assert_eq!((s.state, s.progress, s.next, s.detail), (TrainState::Paused, Some(TrainProgress { done: 1, total: 2 }), None, None));
    assert!(!w.learner.train_due(far), "the schedule starts nothing while it is paused");
    assert!(w.layout.job().exists() && w.layout.out().exists(), "its work stays for Resume");
    assert!(!w.layout.texts().exists(), "the texts do not");
    assert_eq!(w.runs().len(), 1);
    assert!(w.learner.learn(LearnAction::Pause).is_err(), "already paused");
    assert!(!w.learner.check(far), "the scheduled check starts nothing");
    assert_eq!(w.runs().len(), 1);
    // A host that starts again still has it paused.
    w.restart();
    let s = w.status();
    assert_eq!((s.state, s.progress), (TrainState::Paused, Some(TrainProgress { done: 1, total: 2 })));
    assert!(!w.learner.train_due(far));
    // Resume (Retrain now does it too): the same texts, from the same resume state.
    w.provider(1, "hydor", Behavior::Write(all.clone()));
    w.flag("hold", false);
    all.lock().unwrap().push(user(T0 + 7, "Written while it was paused: not in the paused run's texts"));
    w.learner.learn(LearnAction::Now).unwrap();
    assert_ne!(w.state(), TrainState::Paused);
    w.end();
    let runs = w.runs();
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[1].get("sha"), first.get("sha"), "the same texts come back");
    assert_eq!(runs[1].get("texts"), first.get("texts"));
    assert_eq!(runs[1].get("had"), "1");
    assert!(w.has_model());
    assert_eq!(w.state(), TrainState::Waiting, "the schedule goes on");
    assert!(w.learner.train_due(far));
}

#[test]
fn a_pause_in_the_middle_of_reading_the_texts_also_ends_as_paused() {
    let w = World::new();
    w.provider(1, "hydor", Behavior::Silent);
    w.learner.learn(LearnAction::Now).unwrap();
    assert_eq!(w.status().detail.as_deref(), Some("Reading what you wrote"));
    until("the provider to be asked", || (!w.hooks.events.lock().unwrap().is_empty()).then_some(()));
    w.learner.learn(LearnAction::Pause).unwrap();
    assert_eq!(w.state(), TrainState::Paused);
    w.end();
    assert_eq!(w.runs().len(), 0, "train.py never started");
    assert_eq!(w.state(), TrainState::Paused);
    assert!(!w.layout.texts().exists());
    // Resume with a provider that answers.
    w.provider(1, "hydor", texts_of(3));
    w.learn_to_end();
    assert_eq!(w.runs().len(), 1);
    assert_eq!(w.state(), TrainState::Waiting);
}

#[test]
fn resume_while_the_paused_run_is_still_ending_goes_round_again() {
    let w = World::new();
    w.provider(1, "hydor", texts_of(3));
    w.flag("hold", true);
    w.flag("slowterm", true);
    w.learner.learn(LearnAction::Now).unwrap();
    w.wait_progress();
    w.learner.learn(LearnAction::Pause).unwrap();
    // It takes a second to save: resume now.
    w.learner.learn(LearnAction::Now).unwrap();
    until("the first run to have saved its place", || w.events_log().contains("termsaved").then_some(()));
    w.flag("hold", false);
    w.flag("slowterm", false);
    w.end();
    assert_eq!(w.runs().len(), 2);
    assert_eq!(w.runs()[1].get("had"), "1");
    assert!(w.has_model());
}

#[test]
fn a_new_published_model_is_learned_from_even_with_nothing_new_and_a_paused_run_from_the_old_one_starts_over() {
    let w = World::new();
    let all = std::sync::Arc::new(std::sync::Mutex::new((0..6).map(|i| user(T0 - 100_000 + i, "x")).collect::<Vec<_>>()));
    w.provider(1, "hydor", Behavior::Write(all.clone()));
    w.learn_to_end();
    assert_eq!(personal_state(&w).base.as_deref(), Some("base-1"), "the model says what it was learnt from");
    w.clock.advance(1000);
    w.learn_to_end();
    assert_eq!(w.runs().len(), 1, "the same base and nothing written: nothing to learn");
    // Another base, and one made by an older version (none written): a run goes ahead with nothing new written.
    for was in [Some("an older published model"), None] {
        let f = w.layout.personal().join("state.json");
        let mut v: serde_json::Value = serde_json::from_slice(&fs::read(&f).unwrap()).unwrap();
        match was {
            Some(b) => v["base"] = b.into(),
            None => drop(v.as_object_mut().unwrap().remove("base")),
        }
        fs::write(&f, v.to_string()).unwrap();
        let k = w.runs().len();
        w.clock.advance(1000);
        w.learn_to_end();
        assert_eq!(w.runs().len(), k + 1, "learnt again from the new one (was {was:?})");
        assert_eq!(personal_state(&w).base.as_deref(), Some("base-1"));
    }
    w.clock.advance(1000);
    let k = w.runs().len();
    w.learn_to_end();
    assert_eq!(w.runs().len(), k, "and then it is up to date");
    // A paused run goes on only from the same base.
    for was in [Some("an older published model"), None] {
        w.learner.learn(LearnAction::Forget).unwrap();
        w.clock.advance(1000);
        w.flag("hold", true);
        let k = w.runs().len();
        w.learner.learn(LearnAction::Now).unwrap();
        w.wait_progress();
        let first = w.runs()[k].clone();
        w.learner.learn(LearnAction::Pause).unwrap();
        w.end();
        let mut job: serde_json::Value = serde_json::from_slice(&fs::read(w.layout.job()).unwrap()).unwrap();
        assert_eq!(job["base"], "base-1", "the run says what it started from");
        match was {
            Some(b) => job["base"] = b.into(),
            None => drop(job.as_object_mut().unwrap().remove("base")),
        }
        fs::write(w.layout.job(), job.to_string()).unwrap();
        fs::write(w.layout.out().join("left-by-the-old-run"), "").unwrap();
        w.flag("hold", false);
        w.clock.advance(1000);
        all.lock().unwrap().push(user(w.clock.at() - 1, "Written while it was paused: a run that starts over has it"));
        w.learn_to_end();
        let second = w.runs()[k + 1].clone();
        assert_ne!(second.get("sha"), first.get("sha"), "it started over with the texts as they are now (was {was:?})");
        assert_eq!(second.get("had"), "0", "its resume state was not used");
        assert!(!w.layout.personal().join("left-by-the-old-run").exists(), "what the old run left is gone");
        assert_eq!(personal_state(&w).base.as_deref(), Some("base-1"));
    }
}

#[test]
fn stop_drops_what_was_learned_the_schedule_waits_its_gap_and_a_paused_run_can_be_stopped_too() {
    let w = World::new();
    w.provider(1, "hydor", texts_of(4));
    assert!(w.learner.learn(LearnAction::Stop).is_err(), "nothing is running or paused");
    w.flag("hold", true);
    w.learner.learn(LearnAction::Now).unwrap();
    w.wait_progress();
    w.clock.advance(1000);
    w.learner.learn(LearnAction::Stop).unwrap();
    assert_ne!(w.state(), TrainState::Running);
    w.end();
    assert!(!w.work().exists(), "its work is gone, the resume state too");
    assert!(!w.has_model(), "nothing was put in");
    let s = w.status();
    assert_eq!((s.state, s.detail), (TrainState::Waiting, None));
    assert!(s.next.unwrap() >= T0 + 1000 + 19 * 3_600_000, "the next run waits its usual gap from the stop");
    // Paused, then stopped.
    w.learner.learn(LearnAction::Now).unwrap();
    w.wait_progress();
    w.learner.learn(LearnAction::Pause).unwrap();
    w.end();
    assert_eq!(w.state(), TrainState::Paused);
    w.learner.learn(LearnAction::Stop).unwrap();
    assert_eq!(w.state(), TrainState::Waiting);
    assert!(!w.work().exists());
    assert!(w.learner.learn(LearnAction::Stop).is_err(), "nothing left to stop");
    assert!(w.learner.learn(LearnAction::Pause).is_err());
    // Stopped while it is being paused (the process has not ended yet): the stop wins.
    w.flag("slowterm", true);
    w.learner.learn(LearnAction::Now).unwrap();
    w.wait_progress();
    w.learner.learn(LearnAction::Pause).unwrap();
    w.learner.learn(LearnAction::Stop).unwrap();
    w.end();
    assert!(!w.work().exists());
    assert_eq!(w.state(), TrainState::Waiting);
    w.flag("hold", false);
    w.flag("slowterm", false);
}

#[test]
fn a_pause_gives_the_trainer_time_to_save_and_a_stop_does_not_wait_for_it() {
    let w = World::with(|t| {
        t.grace_stop = Duration::from_millis(300);
        t.grace_pause = Duration::from_secs(5);
    });
    w.provider(1, "hydor", texts_of(4));
    w.flag("hold", true);
    w.flag("slowterm", true);
    w.learner.learn(LearnAction::Now).unwrap();
    w.wait_progress();
    let saved = || w.events_log().matches("termsaved").count();
    let n = saved();
    w.learner.learn(LearnAction::Pause).unwrap();
    w.end();
    assert_eq!(saved(), n + 1, "it was not killed before it had saved (it needs a second)");
    // Stopped, it is killed soon.
    w.learner.learn(LearnAction::Stop).unwrap();
    w.learner.learn(LearnAction::Now).unwrap();
    w.wait_progress();
    let m = saved();
    let t0 = Instant::now();
    w.learner.learn(LearnAction::Stop).unwrap();
    w.end();
    assert!(t0.elapsed() < Duration::from_millis(900), "killed after the short wait: {:?}", t0.elapsed());
    std::thread::sleep(Duration::from_millis(1200));
    assert_eq!(saved(), m, "and never saved");
    w.flag("hold", false);
    w.flag("slowterm", false);
}

#[test]
fn a_trainer_that_ignores_sigterm_is_killed_after_the_grace() {
    let w = World::new();
    w.provider(1, "hydor", texts_of(4));
    w.flag("hold", true);
    w.flag("ignoreterm", true);
    w.learner.learn(LearnAction::Now).unwrap();
    w.wait_progress();
    let t0 = Instant::now();
    w.learner.learn(LearnAction::Stop).unwrap();
    w.end();
    assert!(t0.elapsed() < Duration::from_secs(3), "{:?}", t0.elapsed());
    w.flag("hold", false);
    w.flag("ignoreterm", false);
}

// ---- the graphics card -------------------------------------------------------------------------------------------------------------

const CARDS: &str = "0, NVIDIA GeForce RTX 4090, 21070, 0\n1, NVIDIA GeForce RTX 4090, 24082, 10\n2, NVIDIA GeForce RTX 3080, 3000, 0\n3, NVIDIA GeForce RTX 4090, 24066, 80";

fn with_card(w: &World, rows: &'static str) -> std::sync::Arc<std::sync::atomic::AtomicUsize> {
    let asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (a2, inner) = (asked.clone(), smi_with(rows, "12.6"));
    *w.smi.lock().unwrap() = Some(std::sync::Arc::new(move |args: &[&str]| {
        a2.fetch_add(1, Ordering::SeqCst);
        inner(args)
    }));
    w.settings(|s| s.train_gpu = true);
    asked
}

#[test]
fn a_run_on_a_card_its_set_up_first_its_environment_and_one_piece_on_a_card_with_room() {
    let mut w = World::new();
    w.gpu_env.cuda_visible_devices = None;
    w.restart();
    w.provider(1, "hydor", texts_of(4));
    with_card(&w, CARDS);
    w.pythons.gate.store(true, Ordering::SeqCst);
    w.flag("hold", true);
    w.learner.learn(LearnAction::Now).unwrap();
    let during = until("the set-up", || Some(w.status()).filter(|s| s.detail.as_deref().is_some_and(|d| d.contains("graphics card"))));
    assert_eq!(during.device, Some(Device { kind: "cuda".into(), name: None }));
    assert_eq!(w.runs().len(), 0, "train.py waits for it");
    w.pythons.gate.store(false, Ordering::SeqCst);
    w.wait_progress();
    let run = w.runs()[0].clone();
    assert_eq!(run.arg("--device"), "cuda");
    assert_eq!(run.arg("--micro-tokens"), run.arg("--batch-tokens"), "the batch in one piece on a card with room");
    assert_eq!(run.get("cvd"), "1", "only the chosen card is visible to it");
    assert_eq!(run.get("order"), "PCI_BUS_ID", "numbered as nvidia-smi numbers them");
    assert_eq!(run.get("nice"), expected_nice(), "its processor side stays at the lowest priority");
    assert_eq!(run.get("py"), "fake-gpu-python");
    assert_eq!(w.pythons.count("prepare_gpu:cu126"), 1);
    let live = w.status();
    assert_eq!(live.device, Some(Device { kind: "cuda".into(), name: Some("NVIDIA GeForce RTX 4090".into()) }));
    assert_eq!(live.no_gpu, None);
    w.flag("hold", false);
    w.end();
    assert!(w.layout.personal().join("model.safetensors").exists());
    assert!(w.learner_state().gpu_hold.is_none(), "a card that worked is not held back");
    // A card with little room: the smaller pieces.
    *w.smi.lock().unwrap() = Some(smi_with("0, Small card, 4500, 0", "12.6"));
    w.clock.advance(1000);
    w.provider(1, "hydor", Behavior::Write(std::sync::Arc::new(std::sync::Mutex::new(vec![user(T0 + 100, "new")]))));
    w.learn_to_end();
    let small = w.runs()[1].clone();
    assert_eq!(small.arg("--device"), "cuda");
    assert!(!small.has("--micro-tokens"), "train.py's own pieces, which fit in under 4 GB");
}

#[test]
fn a_macs_own_graphics() {
    let mut w = World::new();
    w.platform = grayling_learn::gpu::Platform::Mac;
    w.arch = grayling_learn::gpu::Arch::Arm64;
    w.restart();
    w.provider(1, "hydor", texts_of(3));
    w.settings(|s| s.train_gpu = true);
    w.learn_to_end();
    let run = w.runs()[0].clone();
    assert_eq!(run.arg("--device"), "mps");
    assert!(!run.has("--micro-tokens"));
    assert_eq!(w.pythons.count("prepare_gpu:cu126"), 0);
}

#[test]
fn a_setup_that_fails_leaves_the_card_alone_for_a_day_and_the_line_says_why() {
    let mut w = World::new();
    w.gpu_env.cuda_visible_devices = None;
    w.restart();
    w.provider(1, "hydor", texts_of(4));
    let asked = with_card(&w, CARDS);
    w.pythons.gpu_fails.store(true, Ordering::SeqCst);
    w.learn_to_end();
    let run = w.runs()[0].clone();
    assert_eq!(run.arg("--device"), "cpu");
    assert!(!run.has("--micro-tokens"));
    assert_eq!(run.get("cvd"), "", "no card is visible to it");
    let hold = w.learner_state().gpu_hold.unwrap();
    assert!(hold.why.contains("could not be set up: no network"), "{}", hold.why);
    assert!(hold.until >= T0 + 23 * 3_600_000 && hold.until <= T0 + 25 * 3_600_000, "for a day");
    assert!(w.status().no_gpu.unwrap().contains("no network"));
    // Held: not asked about, not set up again.
    let (a0, s0) = (asked.load(Ordering::SeqCst), w.pythons.count("prepare_gpu:cu126"));
    w.clock.advance(1000);
    w.provider(1, "hydor", Behavior::Write(std::sync::Arc::new(std::sync::Mutex::new(vec![user(T0 + 100, "new")]))));
    w.learn_to_end();
    assert_eq!(w.runs()[1].arg("--device"), "cpu");
    assert_eq!((asked.load(Ordering::SeqCst), w.pythons.count("prepare_gpu:cu126")), (a0, s0));
    // The day is over: it is tried again.
    w.clock.advance(25 * 3_600_000);
    w.pythons.gpu_fails.store(false, Ordering::SeqCst);
    w.provider(
        1,
        "hydor",
        Behavior::Write(std::sync::Arc::new(std::sync::Mutex::new(vec![user(T0 + 100, "new"), user(w.clock.at() - 10, "newer")]))),
    );
    w.learn_to_end();
    assert_eq!(w.runs()[2].arg("--device"), "cuda");
    assert!(asked.load(Ordering::SeqCst) > a0);
    assert!(w.learner_state().gpu_hold.is_none());
}

#[test]
fn a_card_that_fails_in_the_run_goes_on_at_once_on_the_processor_with_the_same_texts_and_the_card_is_held_back() {
    let mut w = World::new();
    w.gpu_env.cuda_visible_devices = None;
    w.restart();
    w.provider(1, "hydor", texts_of(4));
    with_card(&w, CARDS);
    w.pythons.gpu_ready.store(true, Ordering::SeqCst);
    w.flag("gpufail", true);
    w.learn_to_end();
    let runs = w.wait_runs(2);
    assert_eq!((runs[0].arg("--device"), runs[1].arg("--device")), ("cuda".to_string(), "cpu".to_string()));
    assert_eq!(runs[1].get("sha"), runs[0].get("sha"), "the same texts");
    assert!(runs[1].has("--resume"), "from its resume state");
    assert_eq!(runs[1].get("cvd"), "");
    assert_eq!(runs[1].get("py"), "fake-python");
    assert!(w.learner_state().gpu_hold.unwrap().why.contains("graphics card failed"));
    let done = w.status();
    assert_eq!(done.state, TrainState::Waiting, "the run itself did not fail");
    assert!(done.no_gpu.unwrap().contains("graphics card failed: Personalising stopped (exit 1): CUDA out of memory"));
    assert!(w.has_model());
    // The processor failing too says it was not the card: no hold.
    w.clock.advance(25 * 3_600_000);
    w.flag("fail", true);
    w.provider(1, "hydor", Behavior::Write(std::sync::Arc::new(std::sync::Mutex::new(vec![user(w.clock.at() - 5, "newer")]))));
    w.learn_to_end();
    assert_eq!(w.runs().len(), 4);
    assert!(w.learner_state().gpu_hold.is_none(), "the card was not at fault");
    assert_eq!(w.state(), TrainState::Failed);
}

#[test]
fn the_setting_off_means_the_card_is_not_even_asked_about() {
    let w = World::new();
    w.provider(1, "hydor", texts_of(4));
    let asked = with_card(&w, CARDS);
    w.settings(|s| s.train_gpu = false);
    w.learn_to_end();
    assert_eq!(w.runs()[0].arg("--device"), "cpu");
    assert_eq!(asked.load(Ordering::SeqCst), 0);
    assert_eq!(w.status().no_gpu, None, "and no reason is given");
}

#[test]
fn a_pause_while_the_environment_is_set_up_stops_it_holds_nothing_back_and_resume_sets_it_up_again() {
    let mut w = World::new();
    w.gpu_env.cuda_visible_devices = None;
    w.restart();
    w.provider(1, "hydor", texts_of(4));
    with_card(&w, CARDS);
    w.pythons.gate.store(true, Ordering::SeqCst);
    w.learner.learn(LearnAction::Now).unwrap();
    until("the set-up", || (w.pythons.count("prepare_gpu:cu126") == 1).then_some(()));
    w.learner.learn(LearnAction::Pause).unwrap();
    w.end();
    assert_eq!(w.runs().len(), 0);
    assert!(w.learner_state().gpu_hold.is_none(), "a stop is not a failure");
    assert_eq!(w.state(), TrainState::Paused);
    w.pythons.gate.store(false, Ordering::SeqCst);
    w.learn_to_end();
    assert_eq!(w.runs()[0].arg("--device"), "cuda");
}

#[test]
fn pytorch_for_the_processor_goes_in_the_first_time_a_run_needs_it_and_the_line_says_so() {
    let w = World::new();
    w.provider(1, "hydor", texts_of(4));
    w.pythons.cpu_ready.store(false, Ordering::SeqCst);
    w.pythons.gate.store(true, Ordering::SeqCst);
    w.learner.learn(LearnAction::Now).unwrap();
    let s = until("the set-up line", || Some(w.status()).filter(|s| s.detail.as_deref() == Some("Installing PyTorch")));
    assert_eq!(s.state, TrainState::Running);
    assert_eq!(w.runs().len(), 0);
    w.pythons.gate.store(false, Ordering::SeqCst);
    w.end();
    assert_eq!(w.runs().len(), 1);
    assert_eq!(w.pythons.count("prepare_cpu"), 1);
    // Not again.
    w.clock.advance(1000);
    w.provider(1, "hydor", Behavior::Write(std::sync::Arc::new(std::sync::Mutex::new(vec![user(T0 + 100, "new")]))));
    w.learn_to_end();
    assert_eq!(w.pythons.count("prepare_cpu"), 1);
    // A set-up that fails says so, and the person gets the failure.
    w.pythons.cpu_ready.store(false, Ordering::SeqCst);
    w.pythons.cpu_fails.store(true, Ordering::SeqCst);
    w.clock.advance(1000);
    w.provider(1, "hydor", Behavior::Write(std::sync::Arc::new(std::sync::Mutex::new(vec![user(w.clock.at() - 1, "newer")]))));
    w.learn_to_end();
    let s = w.status();
    assert_eq!(s.state, TrainState::Failed);
    assert_eq!(s.detail.as_deref(), Some("PyTorch could not be set up: no network"));
    // Stopped during it: "Stopped" is not a failure.
    w.pythons.gate.store(true, Ordering::SeqCst);
    w.learner.learn(LearnAction::Now).unwrap();
    until("it to wait", || (w.pythons.count("prepare_cpu") == 3).then_some(()));
    w.learner.learn(LearnAction::Stop).unwrap();
    w.end();
    assert_ne!(w.state(), TrainState::Failed);
    w.pythons.gate.store(false, Ordering::SeqCst);
}

#[test]
fn a_small_model_that_is_not_set_up_is_a_failure_that_says_so() {
    let w = World::new();
    w.provider(1, "hydor", texts_of(2));
    *w.hooks.release.lock().unwrap() = Err("not set up".into());
    w.learn_to_end();
    let s = w.status();
    assert_eq!((s.state, s.detail.as_deref()), (TrainState::Failed, Some("The small model is not available yet")));
    assert!(w.status().next.is_none());
}

#[test]
fn a_run_waits_for_a_leftover_one_of_an_earlier_host_and_does_not_start_if_turned_off_meanwhile() {
    let w = World::new();
    w.provider(1, "hydor", texts_of(3));
    w.hooks.leftover.store(true, Ordering::SeqCst);
    w.learner.learn(LearnAction::Now).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(w.runs().len(), 0, "it waits");
    assert!(w.learner.active());
    assert!(!w.learner.check(T0 + 400 * 3_600_000), "the scheduled check waits too");
    w.hooks.leftover.store(false, Ordering::SeqCst);
    w.end();
    assert_eq!(w.runs().len(), 1);
    // Turned off while it waited: nothing is started.
    w.hooks.leftover.store(true, Ordering::SeqCst);
    w.clock.advance(1000);
    w.provider(1, "hydor", Behavior::Write(std::sync::Arc::new(std::sync::Mutex::new(vec![user(T0 + 500, "new")]))));
    w.learner.learn(LearnAction::Now).unwrap();
    w.settings(|s| s.personalise = false);
    w.hooks.leftover.store(false, Ordering::SeqCst);
    w.end();
    assert_eq!(w.runs().len(), 1);
    assert!(!w.learner.active());
}
