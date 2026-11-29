//! The parts joined: the program with the fake brain (`GRAYLING_FAKE=1`) through its command line, and what an earlier Hydor kept,
//! adopted into the real stores through the socket.
#![cfg(unix)]

mod common;

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use common::*;
use grayling_host::seams::Parts;
use grayling_host::testing::TestHost;
use grayling_protocol::paths::Paths;
use serde_json::{Value, json};

fn run(home: &Path, args: &[&str]) -> (i32, String, String) {
    let o = Command::new(BIN)
        .args(args)
        .env("GRAYLING_HOME", home)
        .env("GRAYLING_FAKE", "1")
        .env("XDG_CACHE_HOME", home.join("no-cache"))
        .env("HF_ENDPOINT", "http://127.0.0.1:9")
        .output()
        .unwrap();
    (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).to_string(), String::from_utf8_lossy(&o.stderr).to_string())
}

#[test]
fn the_fake_brain_answers_through_the_command_line_and_the_rest_of_the_commands_work() {
    let h = home();
    let paths = Paths::for_home(h.path()).unwrap();
    let _end = Cleanup(paths.clone());
    // suggest starts the host itself, and waits for the (fake) brain to load.
    let (c, out, err) = run(h.path(), &["suggest", "Thanks, I will definately tha"]);
    assert_eq!((c, out.as_str()), (0, "nks for\n"), "{err}");
    let (c, out, _) = run(h.path(), &["suggest", "I will definately ", "--json"]);
    let a: Value = serde_json::from_str(out.trim()).unwrap();
    assert_eq!((c, a["fix"]["word"].clone()), (1, json!("definitely")), "no word to show: exit 1, the fix is in the JSON");
    // Nothing to complete: no suggestion, exit 1, nothing printed.
    let (c, out, _) = run(h.path(), &["suggest", "xyzzy qq"]);
    assert_eq!((c, out.as_str()), (1, ""));

    let (c, out, _) = run(h.path(), &["status"]);
    assert_eq!(c, 0);
    for want in [
        "is ready",
        "Set up:          yes",
        "the published model",
        "Language model:  off (There is no language model with GRAYLING_FAKE)",
        "Connected:",
        "Learning:        idle",
        "Kept as typed:   0 words",
    ] {
        assert!(out.contains(want), "{want:?} not in\n{out}");
    }
    let (c, out, _) = run(h.path(), &["status", "--json"]);
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!((c, v["status"]["state"].clone()), (0, json!("ready")));

    // Settings: shown, changed, refused with the host's words.
    let (c, out, _) = run(h.path(), &["settings"]);
    assert!(c == 0 && out.contains("llm") && out.contains("auto") && out.contains("user_weight"), "{out}");
    let (c, out, _) = run(h.path(), &["settings", "threads", "3"]);
    assert!(c == 0 && out.lines().any(|l| l.starts_with("threads") && l.trim_end().ends_with('3')), "{out}");
    let (c, out, _) = run(h.path(), &["settings", "personalise", "false", "--json"]);
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!((c, v["personalise"].clone(), v["threads"].clone()), (0, json!(false), json!(3)));
    let (c, _, err) = run(h.path(), &["settings", "threads", "99"]);
    assert!(c == 1 && err.contains("threads"), "{err}");
    let (c, _, err) = run(h.path(), &["settings", "llm", "maybe"]);
    assert!(c == 1 && err.contains("llm"), "{err}");
    assert_eq!(run(h.path(), &["settings", "just-one-word"]).0, 2);
    // And kept on disk, only what differs.
    let kept: Value = serde_json::from_slice(&std::fs::read(h.path().join("settings.json")).unwrap()).unwrap();
    assert_eq!(kept, json!({"threads": 3, "personalise": false}));

    // Kept words.
    let (c, out, _) = run(h.path(), &["keep", "teh"]);
    assert!(c == 0 && out.contains("1 words"), "{out}");
    assert_eq!(run(h.path(), &["keep", "two words"]).0, 1);
    assert!(run(h.path(), &["status"]).1.contains("Kept as typed:   1 words"));
    assert_eq!(run(h.path(), &["forget-kept"]).0, 0);
    assert!(run(h.path(), &["status"]).1.contains("Kept as typed:   0 words"));

    // Learning is refused with the reason (the fake has nothing to learn into); its status is idle.
    let (c, _, err) = run(h.path(), &["learn", "now"]);
    assert!(c == 1 && err.contains("not available"), "{err}");
    let (c, out, _) = run(h.path(), &["learn", "status"]);
    assert!(c == 0 && out.contains("idle"), "{out}");
    assert_eq!(run(h.path(), &["learn", "forget"]).0, 1, "asks first, and is not asked");
    assert_eq!(run(h.path(), &["learn"]).0, 2);

    // Every command has its own help.
    for cmd in [
        "serve",
        "status",
        "info",
        "stop",
        "suggest",
        "setup",
        "settings",
        "learn",
        "keep",
        "forget-kept",
        "http",
        "try",
        "uninstall-data",
        "version",
    ] {
        let (c, out, _) = run(h.path(), &[cmd, "--help"]);
        assert!(c == 0 && out.starts_with(&format!("grayling {cmd}")), "{cmd}: {out}");
    }
    assert!(run(h.path(), &["setup"]).1.contains("Nothing to set up"));
    assert_eq!(run(h.path(), &["info"]).0, 0);

    // uninstall-data stops the host and removes the folder (after asking: --yes says yes).
    let (c, out, _) = run(h.path(), &["uninstall-data"]);
    assert_eq!(c, 1, "not asked, so not done: {out}");
    assert!(h.path().join("settings.json").exists());
    let (c, out, err) = run(h.path(), &["uninstall-data", "--yes"]);
    assert_eq!(c, 0, "{out}{err}");
    assert!(!h.path().exists(), "{out}");
    assert!(until(Duration::from_secs(5), || hosts_of(h.path()).is_empty().then_some(())).is_some(), "the host ended");
    // (The temporary folder is gone: the guard of `home()` is fine with that.)
    std::fs::create_dir_all(h.path()).unwrap();
}

#[test]
fn stop_wait_comes_back_only_when_the_hosts_process_has_ended() {
    let h = home();
    let paths = Paths::for_home(h.path()).unwrap();
    let _end = Cleanup(paths.clone());
    assert_eq!(run(h.path(), &["suggest", "Thanks, I will definately tha"]).0, 0, "starts the host");
    assert_eq!(hosts_of(h.path()).len(), 1);
    let (c, out, err) = run(h.path(), &["stop", "--wait"]);
    assert_eq!((c, out.as_str()), (0, "Stopped.\n"), "{err}");
    // Not "within a few seconds": at once, which is what the installer needs before it replaces the file.
    assert!(hosts_of(h.path()).is_empty(), "the host's process had not ended when --wait came back");
    let (c, out, _) = run(h.path(), &["stop", "--wait"]);
    assert_eq!((c, out.as_str()), (0, "The engine host is not running.\n"));
    // --folder is for Windows.
    let (c, _, err) = run(h.path(), &["stop", "--folder"]);
    assert!(c == 2 && err.contains("for Windows"), "{err}");
    assert_eq!(run(h.path(), &["stop", "--nonsense"]).0, 2);
}

#[test]
fn uninstall_data_leaves_a_folder_that_is_not_graylings() {
    let h = home();
    std::fs::write(h.path().join("notes.txt"), "mine").unwrap();
    let (c, _, err) = run(h.path(), &["uninstall-data", "--yes"]);
    assert_eq!(c, 1);
    assert!(err.contains("does not look like Grayling's"), "{err}");
    assert!(h.path().join("notes.txt").exists());
}

#[test]
fn what_an_earlier_hydor_kept_is_adopted_once_into_the_real_stores() {
    let h = home();
    let paths = Paths::for_home(h.path()).unwrap();
    let hydor = tempfile::Builder::new().prefix("hydor-data-").tempdir().unwrap();
    // A made-up Hydor folder: a personal model, llama.cpp's pinned build, and Python environments that do not run.
    let personal = hydor.path().join("suggest/personal");
    std::fs::create_dir_all(personal.join("train")).unwrap();
    for (f, c) in [("model.safetensors", "weights"), ("config.json", "{}"), ("meta.json", "{}")] {
        std::fs::write(personal.join(f), c).unwrap();
    }
    std::fs::write(
        personal.join("state.json"),
        json!({"trainedAt": 1_700_000_000_000u64, "since": 5, "base": "oldrev", "tokens": 1234}).to_string(),
    )
    .unwrap();
    std::fs::write(personal.join("train/job.json"), "{}").unwrap();
    let llama = hydor.path().join("suggest/llama");
    std::fs::create_dir_all(llama.join("b12498")).unwrap();
    std::fs::write(llama.join("b12498/llama-server"), "#!/bin/sh\n").unwrap();
    std::fs::write(llama.join("b12498/libggml.so"), "lib").unwrap();
    std::fs::create_dir_all(llama.join("b1")).unwrap();
    let venv = hydor.path().join("suggest/venv");
    std::fs::create_dir_all(&venv).unwrap();
    let models = hydor.path().join("suggest/models-cache");
    std::fs::create_dir_all(&models).unwrap();

    let host = TestHost::start(h.path(), "0.1.0", quiet(), Parts::build(&paths, true)).unwrap();
    let c = client(&host.paths, "hydor");
    // Ours: one setting changed already (it stays), the rest is default (it is taken).
    c.set(json!({"threads": 5})).unwrap();
    let body = json!({
        "usage": {"since": 1_700_000_000_000u64, "total": {"shown": 12, "taken": 3, "typedChars": 99}, "days": {}},
        "judged": {"published:rev:2": {"mix": {"right": vec![1; 40], "total": vec![2; 40]}}},
        "kept": ["Teh", "wich"],
        "settings": {"llm": "off", "quant": "q4", "threads": 3, "userWeight": 8, "trainGpu": false, "precision": 0.5, "enabled": false},
        "personal": personal.display().to_string(),
        "llama": llama.display().to_string(),
        "venv": venv.display().to_string(),
        "models": [models.display().to_string()],
    });
    let done = |v: &Value| -> Vec<String> {
        let mut d: Vec<String> = v["adopted"].as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect();
        d.sort();
        d
    };
    let r = c.request("adopt", body.clone()).unwrap();
    assert_eq!(done(&r), ["judged", "kept", "llama", "personal", "settings", "usage"], "{r}");
    // The counts and the words are ours now.
    let st = c.state().unwrap();
    assert_eq!((st.status.usage.total.shown, st.status.usage.total.taken, st.status.usage.total.typed_chars), (12, 3, 99));
    assert_eq!(st.status.kept, 2);
    assert_eq!(host.service.settings().llm, grayling_protocol::messages::LlmMode::Off, "the service has the settings that were adopted");
    // Settings: taken only where ours was default (threads stays 5), and what the protocol has no setting for is left.
    let s = st.settings;
    assert_eq!(
        (s.llm, s.quant, s.threads, s.user_weight, s.train_gpu),
        (grayling_protocol::messages::LlmMode::Off, grayling_protocol::messages::Quant::Q4, 5, 8, false)
    );
    let on_disk: Value = serde_json::from_slice(&std::fs::read(h.path().join("settings.json")).unwrap()).unwrap();
    assert_eq!(on_disk, json!({"llm": "off", "quant": "q4", "threads": 5, "user_weight": 8, "train_gpu": false}));
    // The personal model moved into place (not the run's work), and what it says of itself came with it.
    assert_eq!(std::fs::read_to_string(h.path().join("personal/model.safetensors")).unwrap(), "weights");
    assert!(!h.path().join("personal/train").exists());
    assert_eq!(std::fs::read_to_string(personal.join("model.safetensors")).unwrap(), "weights", "the source is copied from, never moved");
    assert!(personal.join("train/job.json").exists());
    let state: Value = serde_json::from_slice(&std::fs::read(h.path().join("personal/state.json")).unwrap()).unwrap();
    assert_eq!((state["trainedAt"].clone(), state["base"].clone()), (json!(1_700_000_000_000u64), json!("oldrev")));
    assert!(!h.path().join("personal.adopting").exists());
    // llama.cpp: the pinned build's folder, whole.
    assert!(h.path().join("llama/b12498/llama-server").is_file() && h.path().join("llama/b12498/libggml.so").is_file());
    assert!(llama.join("b12498/llama-server").is_file(), "llama.cpp is copied from, never moved");
    // Again: nothing is adopted twice, and nothing that was moved is missed (no error either).
    let r = c.request("adopt", body.clone()).unwrap();
    assert_eq!(done(&r), Vec::<String>::new(), "{r}");
    assert_eq!(c.state().unwrap().status.usage.total.shown, 12);
    // A relative folder or a file is refused; a folder that is not there is nothing.
    let e = c.request("adopt", json!({"personal": "relative/dir"})).unwrap_err();
    assert_eq!(e.code(), Some("cannot"));
    let file = hydor.path().join("a-file");
    std::fs::write(&file, "x").unwrap();
    assert_eq!(c.request("adopt", json!({"llama": file.display().to_string()})).unwrap_err().code(), Some("cannot"));
    assert_eq!(done(&c.request("adopt", json!({"personal": "/definitely/not/here"})).unwrap()), Vec::<String>::new());
    // Another client's counts are its own: Hydor's `usage` came to the client that sent it.
    let other = client(&host.paths, "desktop");
    assert_eq!(other.state().unwrap().status.usage.total.shown, 0);
    assert_eq!(done(&other.request("adopt", json!({"usage": {"total": {"shown": 4}}})).unwrap()), ["usage"]);
    assert_eq!(other.state().unwrap().status.usage.total.shown, 4);
}

#[test]
fn a_personal_model_that_is_not_whole_is_refused_and_one_of_ours_is_kept() {
    let h = home();
    let paths = Paths::for_home(h.path()).unwrap();
    let hydor = tempfile::tempdir().unwrap();
    let personal = hydor.path().join("personal");
    std::fs::create_dir_all(&personal).unwrap();
    std::fs::write(personal.join("model.safetensors"), "w").unwrap();
    let host = TestHost::start(h.path(), "0.1.0", quiet(), Parts::build(&paths, true)).unwrap();
    let c = client(&host.paths, "hydor");
    let e = c.request("adopt", json!({"personal": personal.display().to_string()})).unwrap_err();
    assert!(e.to_string().contains("not a personal model"), "{e}");
    assert!(personal.join("model.safetensors").exists(), "nothing is taken from a folder that is refused");
    // Ours is there: Hydor's is left alone.
    let ours = h.path().join("personal");
    std::fs::create_dir_all(&ours).unwrap();
    for f in ["model.safetensors", "config.json", "state.json"] {
        std::fs::write(ours.join(f), "ours").unwrap();
        std::fs::write(personal.join(f), "theirs").unwrap();
    }
    let r = c.request("adopt", json!({"personal": personal.display().to_string()})).unwrap();
    assert_eq!(r["adopted"], json!([]));
    assert_eq!(std::fs::read_to_string(ours.join("config.json")).unwrap(), "ours");
    assert_eq!(std::fs::read_to_string(personal.join("config.json")).unwrap(), "theirs");
}

/// The folders an earlier Hydor kept that a live Hydor may still be using, as far as a test can make them.
fn old_hydor(root: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let personal = root.join("suggest/personal");
    std::fs::create_dir_all(&personal).unwrap();
    for (f, c) in [
        ("model.safetensors", "weights"),
        ("config.json", "{}"),
        ("meta.json", "{}"),
        ("state.json", "{\"trainedAt\": 1700000000000, \"since\": 5, \"base\": \"r\", \"tokens\": 1}"),
    ] {
        std::fs::write(personal.join(f), c).unwrap();
    }
    let llama = root.join("suggest/llama");
    std::fs::create_dir_all(llama.join("b12498")).unwrap();
    std::fs::write(llama.join("b12498/llama-server"), "#!/bin/sh\n").unwrap();
    (personal, llama)
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> =
        std::fs::read_dir(dir).map(|r| r.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    v.sort();
    v
}

#[test]
fn a_folder_reached_through_a_symbolic_link_is_never_taken_from_and_llama_is_copied() {
    use std::os::unix::fs::symlink;
    let h = home();
    let paths = Paths::for_home(h.path()).unwrap();
    // A live app's folders, and a scratch Hydor folder whose llama is a link to the live app's (the mistake that was met).
    let live = tempfile::Builder::new().prefix("live-app-").tempdir().unwrap();
    let (live_personal, live_llama) = old_hydor(live.path());
    let scratch = tempfile::Builder::new().prefix("scratch-").tempdir().unwrap();
    std::fs::create_dir_all(scratch.path().join("suggest")).unwrap();
    symlink(&live_llama, scratch.path().join("suggest/llama")).unwrap();
    symlink(&live_personal, scratch.path().join("suggest/personal")).unwrap();
    let before = (names(&live_llama), names(&live_llama.join("b12498")), names(&live_personal));
    let host = TestHost::start(h.path(), "0.1.0", quiet(), Parts::build(&paths, true)).unwrap();
    let c = client(&host.paths, "hydor");
    let r = c
        .request("adopt", json!({"llama": scratch.path().join("suggest/llama").display().to_string(), "personal": scratch.path().join("suggest/personal").display().to_string()}))
        .unwrap();
    let mut done: Vec<&str> = r["adopted"].as_array().unwrap().iter().map(|x| x.as_str().unwrap()).collect();
    done.sort();
    assert_eq!(done, ["llama", "personal"], "{r}");
    // What was brought in is here; what it came from is as it was, link and all.
    assert!(h.path().join("llama/b12498/llama-server").is_file());
    assert_eq!(std::fs::read_to_string(h.path().join("personal/model.safetensors")).unwrap(), "weights");
    assert_eq!(before, (names(&live_llama), names(&live_llama.join("b12498")), names(&live_personal)));
    assert!(live_llama.join("b12498/llama-server").is_file() && live_personal.join("model.safetensors").is_file());
    assert!(std::fs::symlink_metadata(scratch.path().join("suggest/llama")).unwrap().file_type().is_symlink());
    // Nothing of a half-made copy is left beside the places.
    assert!(!h.path().join("personal.adopting").exists() && !h.path().join("llama/b12498.partial").exists());
}

/// A Python environment as an earlier Hydor made it, whose python takes `secs` to run (as an import of PyTorch does).
fn fake_venv(dir: &Path, secs: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    let py = dir.join("bin/python");
    std::fs::write(&py, format!("#!/bin/sh\nsleep {secs}\nexit 0\n")).unwrap();
    std::fs::set_permissions(&py, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(dir.join(".packages"), grayling_fetch::pins::HYDOR_TRAIN_PACKAGES).unwrap();
}

#[test]
fn the_python_environments_are_moved_last_in_the_background_and_only_real_folders() {
    use std::os::unix::fs::symlink;
    let h = home();
    let paths = Paths::for_home(h.path()).unwrap();
    let hydor = tempfile::Builder::new().prefix("hydor-data-").tempdir().unwrap();
    let (personal, _llama) = old_hydor(hydor.path());
    let venv = hydor.path().join("suggest/venv");
    fake_venv(&venv, 2);
    // The graphics card's one is a link to an environment that is somebody else's: it is never taken.
    let theirs = tempfile::Builder::new().prefix("live-venv-").tempdir().unwrap();
    fake_venv(&theirs.path().join("venv-gpu"), 0);
    symlink(theirs.path().join("venv-gpu"), hydor.path().join("suggest/venv-gpu")).unwrap();
    let host = TestHost::start(h.path(), "0.1.0", quiet(), Parts::build(&paths, true)).unwrap();
    let c = client(&host.paths, "hydor");
    let t = std::time::Instant::now();
    let r = c
        .request(
            "adopt",
            json!({"personal": personal.display().to_string(), "usage": {"total": {"shown": 2}}, "venv": venv.display().to_string(), "venv_gpu": hydor.path().join("suggest/venv-gpu").display().to_string()}),
        )
        .unwrap();
    let took = t.elapsed();
    let mut done: Vec<&str> = r["adopted"].as_array().unwrap().iter().map(|x| x.as_str().unwrap()).collect();
    done.sort();
    assert_eq!(done, ["personal", "usage"], "{r}");
    assert!(took < Duration::from_millis(1500), "the answer does not wait for the python of the environment ({took:?})");
    assert!(venv.exists() && !h.path().join("venv").exists(), "still where it was when the answer comes");
    // A moment later it has moved, whole, with this version's marker.
    for _ in 0..200 {
        let marker = std::fs::read_to_string(h.path().join("venv/.packages")).unwrap_or_default();
        if marker.trim() == grayling_fetch::pins::LEARN_PACKAGES && !h.path().join("venv/.packages.new").exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(h.path().join("venv/bin/python").is_file(), "moved in");
    assert!(!venv.exists());
    assert_eq!(std::fs::read_to_string(h.path().join("venv/.packages")).unwrap().trim(), grayling_fetch::pins::LEARN_PACKAGES);
    assert!(!h.path().join("venv/.packages.new").exists());
    // The link was left as it was, and so was what it points to.
    assert!(std::fs::symlink_metadata(hydor.path().join("suggest/venv-gpu")).unwrap().file_type().is_symlink());
    assert!(theirs.path().join("venv-gpu/bin/python").is_file() && !h.path().join("venv-gpu").exists());
}
