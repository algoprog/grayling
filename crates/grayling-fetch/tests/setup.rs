//! The host's side: where things are, what is reused, what is downloaded (through the child), and how it is stopped.

mod common;
use common::*;
use grayling_fetch::pins::Pins;
use grayling_fetch::{Cancel, Fetching, Overrides, Platform, Quant, Setup, SetupError};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

const DAY: Duration = Duration::from_secs(24 * 3600);

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> =
        fs::read_dir(dir).map(|r| r.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    v.sort();
    v
}

#[cfg(unix)]
fn ino(p: &Path) -> u64 {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(p).unwrap().ino()
}

#[test]
fn the_small_model_is_downloaded_whole_and_marked() {
    let f = fixture("r1111111111111111");
    let s = &f.setup;
    assert!(!s.ready());
    assert_eq!(s.problem().as_deref(), Some("The word-suggestion model is not downloaded yet"));
    let dir = s.release_dir();
    assert_eq!(dir, f.cache.join("suggest-49m-r11111111111"));
    let lines = Lines::default();
    s.prepare_release(lines.sink(), &Cancel::new()).unwrap();
    assert!(s.ready());
    assert_eq!(fs::read_to_string(dir.join(".complete")).unwrap(), "r1111111111111111");
    assert!(dir.join(".used").exists(), "the release in use is marked");
    for (n, b) in small_model("r1111111111111111") {
        assert_eq!(fs::read(dir.join(&n)).unwrap(), b, "{n}");
    }
    assert!(lines.has("Downloading the small model: "), "{:?}", lines.all());
    assert!(lines.has("Checking the small model"), "{:?}", lines.all());
    assert_eq!(f.server.hits().len(), 4);
    for h in f.server.hits() {
        assert_eq!(h.header("user-agent"), Some("grayling"));
    }
    // Ready already: nothing is asked of the server.
    f.server.clear();
    s.prepare_release(|_| {}, &Cancel::new()).unwrap();
    assert!(f.server.hits().is_empty());
    assert!(names(&dir).iter().all(|n| !n.ends_with(".part") && !n.ends_with(".copying")));
    // A file taken away makes it not ready.
    fs::remove_file(dir.join("a.bin")).unwrap();
    assert!(!s.ready());
}

#[test]
fn the_bytes_of_a_download_are_told_beside_its_text_and_gone_when_it_ends() {
    let f = fixture("r1111111111111111");
    let s = f.setup.clone();
    assert_eq!(s.download_bytes_now(), None);
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let (me, log) = (s.clone(), seen.clone());
    s.prepare_release(move |_| log.lock().unwrap().push(me.download_bytes_now()), &Cancel::new()).unwrap();
    let seen = seen.lock().unwrap();
    let all: Vec<_> = seen.iter().flatten().collect();
    assert!(!all.is_empty(), "the numbers came with the text: {seen:?}");
    let total: u64 = small_model("r1111111111111111").iter().map(|(_, b)| b.len() as u64).sum();
    for b in &all {
        assert_eq!(b.what, Fetching::Small);
        assert!(b.done <= b.total, "{b:?}");
    }
    assert_eq!(all[0].total, total, "the total is all the small model's files");
    assert_eq!(all.last().unwrap().done, total, "and the last look has all of them");
    assert_eq!(s.download_bytes_now(), None, "nothing is downloaded any more");
    // The language model's file says which it is.
    let (me, log) = (s.clone(), std::sync::Arc::new(std::sync::Mutex::new(Vec::new())));
    let l2 = log.clone();
    s.prepare_gguf(Quant::Q8, move |_| l2.lock().unwrap().push(me.download_bytes_now()), &Cancel::new()).unwrap();
    assert!(log.lock().unwrap().iter().flatten().all(|b| b.what == Fetching::Llm));
    assert_eq!(s.download_bytes_now(), None);
}

#[test]
fn a_new_release_takes_the_files_that_did_not_change_from_the_older_one() {
    let f = fixture("r1111111111111111");
    f.setup.prepare_release(|_| {}, &Cancel::new()).unwrap();
    let old = f.setup.release_dir();
    // The second revision, on the same server and cache.
    let (_, files2) = small_pins("r2222222222222222");
    for (n, b) in &files2 {
        f.server.set(&format!("/test/small/resolve/r2222222222222222/{n}"), Route::File(b.clone()));
    }
    let pins2 = test_pins("r2222222222222222", None, None, &f.server.base());
    let s2 = f.setup.clone().with_pins(pins2);
    // A decoy older folder: a file of the right size that is another file, and one of the wrong size: neither is taken.
    let decoy = f.cache.join("suggest-49m-decoy");
    fs::create_dir_all(decoy.join("replay")).unwrap();
    fs::write(decoy.join("b.json"), br#"{"v":"zzz"}"#).unwrap();
    fs::write(decoy.join("a.bin"), vec![b'A'; 10]).unwrap();
    age(&decoy, 8 * DAY);
    let (hour, filling) = (f.cache.join("suggest-49m-anhourago"), f.cache.join("suggest-49m-filling"));
    for d in [&hour, &filling] {
        fs::create_dir_all(d).unwrap();
    }
    fs::write(hour.join(".complete"), "x").unwrap();
    fs::write(hour.join(".used"), "x").unwrap();
    fs::write(filling.join("big.bin.part"), "x").unwrap();
    age(&hour, Duration::from_secs(3600));

    f.server.clear();
    let lines = Lines::default();
    s2.prepare_release(lines.sink(), &Cancel::new()).unwrap();
    let mut asked: Vec<String> = f.server.hits().into_iter().map(|h| h.path).collect();
    asked.sort();
    assert_eq!(
        asked,
        ["/test/small/resolve/r2222222222222222/b.json", "/test/small/resolve/r2222222222222222/d.txt"],
        "only the changed files were fetched"
    );
    assert!(lines.has("Looking for what an older small model has"));
    let fresh = s2.release_dir();
    assert_ne!(fresh, old);
    for (n, b) in &files2 {
        assert_eq!(&fs::read(fresh.join(n)).unwrap(), b, "{n}");
    }
    assert_eq!(fs::read_to_string(fresh.join(".complete")).unwrap(), "r2222222222222222");
    #[cfg(unix)]
    assert_eq!(ino(&fresh.join("a.bin")), ino(&old.join("a.bin")), "an unchanged file is a link to the older release's, not a copy");
    assert!(fresh.join(".used").exists());
    assert!(!decoy.exists(), "a release no copy used for 8 days is removed");
    assert!(old.exists() && hour.exists() && filling.exists(), "one used lately, one used an hour ago and one being downloaded into stay");
    for d in [&fresh, &old] {
        assert!(fs::read_dir(d).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().ends_with(".copying")));
    }
    // Another copy of the app on the older revision shares the cache: its folder stays while it uses it, and goes a week after it stops.
    f.server.clear();
    s2.prepare_release(|_| {}, &Cancel::new()).unwrap();
    assert!(f.server.hits().is_empty());
    assert!(old.exists() && hour.exists() && filling.exists(), "the already-whole path keeps them too");
    age(&old, 8 * DAY);
    age(&filling, 8 * DAY);
    s2.prepare_release(|_| {}, &Cancel::new()).unwrap();
    assert!(!old.exists() && !filling.exists(), "on the already-whole path an abandoned one goes");
    assert!(hour.exists() && fresh.exists());
    // tidy alone marks the release too, and takes the time to look at.
    fs::remove_file(fresh.join(".used")).unwrap();
    s2.tidy();
    assert!(fresh.join(".used").exists());
    s2.tidy_at(std::time::SystemTime::now() + 8 * DAY);
    assert!(!hour.exists(), "a week after its last use it goes");
    // A release not downloaded whole is not marked, and takes nothing away.
    let keep = f.cache.join("suggest-49m-keep");
    fs::create_dir_all(&keep).unwrap();
    age(&keep, 30 * DAY);
    fs::rename(fresh.join(".complete"), f.dir.path().join("complete.bak")).unwrap();
    s2.tidy();
    assert!(keep.exists());
    fs::rename(f.dir.path().join("complete.bak"), fresh.join(".complete")).unwrap();
    s2.tidy();
    assert!(!keep.exists(), "and with the release as it was, it goes");
}

#[test]
fn what_an_earlier_hydor_left_is_linked_not_downloaded_and_never_touched() {
    let f = fixture("r1111111111111111");
    let hydor = f.dir.path().join("hydor-cache");
    let old = hydor.join("hydor-suggest-49m-aaaaaaaaaaaa");
    for (n, b) in small_model("r1111111111111111") {
        fs::create_dir_all(old.dir_of(&n)).unwrap();
        fs::write(old.join(&n), b).unwrap();
    }
    // …with one file that is another file of the same size.
    fs::write(old.join("d.txt"), "xxx").unwrap();
    let g = hydor.join("qwen3.5-0.8b-base-bbbbbbbbbbbb");
    fs::create_dir_all(&g).unwrap();
    fs::write(g.join("m-q8.gguf"), gguf_body(8)).unwrap();
    age(&old, 40 * DAY);
    age(&g, 40 * DAY);
    let before = (names(&old), names(&g), fs::metadata(&old).unwrap().modified().unwrap());
    let s = f.setup.clone().with_hydor_cache(Some(hydor.clone()));
    s.prepare_release(|_| {}, &Cancel::new()).unwrap();
    s.prepare_gguf(Quant::Q8, |_| {}, &Cancel::new()).unwrap();
    let asked: Vec<String> = f.server.hits().into_iter().map(|h| h.path).collect();
    assert_eq!(asked, ["/test/small/resolve/r1111111111111111/d.txt"], "all but the file that differs came from Hydor's cache");
    assert_eq!(fs::read(s.release_dir().join("d.txt")).unwrap(), b"one");
    assert_eq!(fs::read(s.gguf_path(Quant::Q8).unwrap()).unwrap(), gguf_body(8));
    #[cfg(unix)]
    {
        assert_eq!(ino(&s.release_dir().join("replay/c.bin")), ino(&old.join("replay/c.bin")), "linked");
        assert_eq!(ino(&s.gguf_path(Quant::Q8).unwrap()), ino(&g.join("m-q8.gguf")));
    }
    // The tidy never takes anything from Hydor's cache, however old.
    s.tidy_at(std::time::SystemTime::now() + 90 * DAY);
    assert_eq!(before, (names(&old), names(&g), fs::metadata(&old).unwrap().modified().unwrap()));
    assert!(old.exists() && g.exists());
}

#[test]
fn what_an_earlier_hydor_left_is_adopted_without_a_request_and_what_is_to_download_is_counted() {
    let f = fixture("r1111111111111111");
    let hydor = f.dir.path().join("hydor-cache");
    let old = hydor.join("hydor-suggest-49m-aaaaaaaaaaaa");
    for (n, b) in small_model("r1111111111111111") {
        fs::create_dir_all(old.dir_of(&n)).unwrap();
        fs::write(old.join(&n), b).unwrap();
    }
    let g = hydor.join("qwen3.5-0.8b-base-bbbbbbbbbbbb");
    fs::create_dir_all(&g).unwrap();
    fs::write(g.join("m-q8.gguf"), gguf_body(8)).unwrap();
    let s = &f.setup;
    let small: u64 = s.pins().small_files.iter().map(|f| f.bytes).sum();
    let (q8, q4) = (s.pins().gguf_q8.bytes, s.pins().gguf_q4.bytes);
    let llama = s.pins().llama_assets[&s.platform().key()].bytes;
    assert_eq!(s.download_bytes(None), small);
    assert_eq!(s.download_bytes(Some(Quant::Q8)), small + q8 + llama);
    assert_eq!(s.download_bytes(Some(Quant::Q4)), small + q4 + llama);
    // Nothing there: nothing taken.
    assert!(s.adopt_models(&f.dir.path().join("nowhere")).done.is_empty());
    let a = s.adopt_models(&hydor);
    assert_eq!(a.done, ["small model"], "the small model is there when the call returns; the language model is checked in the background");
    let mut took = a.done.clone();
    took.extend(a.later.expect("the language model's check goes on in a thread").join().unwrap());
    took.sort();
    assert_eq!(took, ["language model q8", "small model"]);
    assert!(f.server.hits().is_empty(), "nothing was asked of the server");
    assert!(s.ready());
    assert_eq!(fs::read_to_string(s.release_dir().join(".complete")).unwrap(), "r1111111111111111");
    assert_eq!(fs::read(s.gguf_path(Quant::Q8).unwrap()).unwrap(), gguf_body(8));
    assert!(s.gguf_path(Quant::Q4).is_none());
    #[cfg(unix)]
    assert_eq!(ino(&s.release_dir().join("a.bin")), ino(&old.join("a.bin")), "linked, not copied");
    assert_eq!(s.download_bytes(None), 0);
    assert_eq!(s.download_bytes(Some(Quant::Q8)), llama);
    // Again: nothing new. A release with a file that is not the pinned one is not made whole.
    assert!(s.adopt_models(&hydor).done.is_empty());
    let f2 = fixture("r1111111111111111");
    let bad = f2.dir.path().join("hydor-cache");
    let o2 = bad.join("hydor-suggest-49m-aaaaaaaaaaaa");
    for (n, b) in small_model("r1111111111111111") {
        fs::create_dir_all(o2.dir_of(&n)).unwrap();
        fs::write(o2.join(&n), b).unwrap();
    }
    fs::write(o2.join("d.txt"), "xxx").unwrap();
    assert!(f2.setup.adopt_models(&bad).done.is_empty());
    assert!(!f2.setup.ready(), "a file that differs is not taken, and the folder is not marked whole");
}

/// `dir_of("replay/c.bin")` is the folder to make.
trait DirOf {
    fn dir_of(&self, name: &str) -> PathBuf;
}
impl DirOf for PathBuf {
    fn dir_of(&self, name: &str) -> PathBuf {
        self.join(name).parent().unwrap().to_path_buf()
    }
}

#[test]
fn a_copy_is_made_when_a_link_cannot_be() {
    let d = tempfile::tempdir().unwrap();
    let from = d.path().join("src");
    fs::write(&from, b"data").unwrap();
    fs::write(d.path().join("dest.part"), b"half").unwrap();
    let dest = d.path().join("sub").join("dest");
    assert!(grayling_fetch::setup::bring_in(&from, &dest));
    assert_eq!(fs::read(&dest).unwrap(), b"data");
    assert!(!dest.with_file_name("dest.part").exists());
    assert!(!grayling_fetch::setup::bring_in(&d.path().join("nothing"), &d.path().join("x")), "false when neither worked");
    assert!(!d.path().join("x.copying").exists());
}

#[test]
fn a_model_folder_of_ones_own_is_used_as_it_is() {
    let f = fixture("r1111111111111111");
    let own = f.dir.path().join("own");
    let s = f.setup.clone().with_overrides(Overrides { model_dir: Some(own.clone()), ..Default::default() });
    assert_eq!(s.release_dir(), own);
    assert!(s.own_release());
    assert_eq!(s.base_id(), format!("dir:{}", own.display()));
    assert!(s.problem().unwrap().contains("GRAYLING_MODEL_DIR") && s.problem().unwrap().contains("has no a.bin"));
    let e = s.prepare_release(|_| {}, &Cancel::new()).unwrap_err();
    assert!(e.to_string().contains("GRAYLING_MODEL_DIR"), "{e}");
    assert!(f.server.hits().is_empty());
    fs::create_dir_all(own.join("replay")).unwrap();
    for (n, b) in small_model("r1111111111111111") {
        fs::write(own.join(n), b).unwrap();
    }
    assert!(s.ready());
    s.prepare_release(|_| {}, &Cancel::new()).unwrap();
    assert!(!own.join(".used").exists() && !own.join(".complete").exists(), "nothing is written there");
    assert_eq!(f.setup.base_id(), "r1111111111111111");
}

#[test]
fn the_language_model_comes_in_two_sizes() {
    let f = fixture("r1111111111111111");
    let s = &f.setup;
    assert!(s.gguf_path(Quant::Q4).is_none());
    let lines = Lines::default();
    s.prepare_gguf(Quant::Q4, lines.sink(), &Cancel::new()).unwrap();
    assert_eq!(fs::read(s.gguf_path(Quant::Q4).unwrap()).unwrap(), gguf_body(4));
    assert!(s.gguf_path(Quant::Q8).is_none());
    assert!(lines.has("Downloading the language model: "), "{:?}", lines.all());
    assert!(lines.has("Checking the language model"), "{:?}", lines.all());
    f.server.clear();
    s.prepare_gguf(Quant::Q4, |_| {}, &Cancel::new()).unwrap();
    assert!(f.server.hits().is_empty());
    // A file of one's own: used as it is, and an error when it is not there.
    let own = f.dir.path().join("own.gguf");
    let s2 = s.clone().with_overrides(Overrides { gguf: Some(own.clone()), ..Default::default() });
    assert!(s2.gguf_path(Quant::Q8).is_none());
    let e = s2.prepare_gguf(Quant::Q8, |_| {}, &Cancel::new()).unwrap_err();
    assert!(e.to_string().contains("GRAYLING_GGUF"), "{e}");
    fs::write(&own, b"mine").unwrap();
    assert_eq!(s2.gguf_path(Quant::Q8), Some(own));
    s2.prepare_gguf(Quant::Q8, |_| {}, &Cancel::new()).unwrap();
}

#[test]
fn a_wrong_checksum_is_an_error_and_leaves_nothing() {
    let f = fixture("r1111111111111111");
    let mut p = f.setup.pins().clone();
    p.gguf_q8.sha256 = sha(b"not it");
    let s = f.setup.clone().with_pins(p);
    let e = s.prepare_gguf(Quant::Q8, |_| {}, &Cancel::new()).unwrap_err();
    assert!(e.to_string().contains("damaged"), "{e}");
    assert!(s.gguf_path(Quant::Q8).is_none());
    assert!(names(&s.gguf_dir()).is_empty(), "{:?}", names(&s.gguf_dir()));
}

#[test]
fn not_enough_disk_is_said_with_the_size() {
    let f = fixture("r1111111111111111");
    let mut p = f.setup.pins().clone();
    p.gguf_q8.bytes = 1 << 60;
    let e = f.setup.clone().with_pins(p).prepare_gguf(Quant::Q8, |_| {}, &Cancel::new()).unwrap_err();
    assert!(e.to_string().starts_with("Not enough disk space for the language model ("), "{e}");
    assert!(f.server.hits().is_empty());
}

#[test]
fn llama_cpp_is_downloaded_and_unpacked() {
    let f = fixture("r1111111111111111");
    let s = &f.setup;
    assert!(s.llama_binary().is_none());
    let lines = Lines::default();
    s.prepare_llama(lines.sink(), &Cancel::new()).unwrap();
    let bin = s.llama_binary().unwrap();
    assert_eq!(bin, f.data.join("llama").join("b1").join(exe("llama-server")));
    assert!(bin.parent().unwrap().join("libx.so").exists());
    assert!(lines.has("Downloading llama.cpp: "), "{:?}", lines.all());
    assert!(lines.has("Unpacking llama.cpp"), "{:?}", lines.all());
    assert!(names(&f.data.join("llama")) == ["b1"], "{:?}", names(&f.data.join("llama")));
    assert!(!f.data.join("downloads").exists(), "the archive is gone");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&bin).unwrap().permissions().mode() & 0o777, 0o755);
    }
    f.server.clear();
    s.prepare_llama(|_| {}, &Cancel::new()).unwrap();
    assert!(f.server.hits().is_empty());
}

#[test]
fn llama_cpp_where_it_has_no_build_says_where_and_one_of_ones_own_is_used() {
    let f = fixture("r1111111111111111");
    let s = f.setup.clone().with_platform(Platform::new("linux", "riscv64"));
    let why = s.llama_unavailable().unwrap();
    assert_eq!(why, "llama.cpp has no ready-made build for linux riscv64: set GRAYLING_LLAMA_SERVER to one");
    assert_eq!(s.prepare_llama(|_| {}, &Cancel::new()), Err(SetupError::Failed(why)));
    assert!(f.server.hits().is_empty());
    let own = f.dir.path().join("my-llama-server");
    let s2 = s.clone().with_overrides(Overrides { llama_server: Some(own.clone()), ..Default::default() });
    assert!(s2.llama_unavailable().is_none());
    assert!(s2.llama_binary().is_none());
    let e = s2.prepare_llama(|_| {}, &Cancel::new()).unwrap_err();
    assert!(e.to_string().contains("GRAYLING_LLAMA_SERVER"), "{e}");
    fs::write(&own, b"").unwrap();
    assert_eq!(s2.llama_binary(), Some(own));
    s2.prepare_llama(|_| {}, &Cancel::new()).unwrap();
    // Every system the pins have a build for works.
    let real = Pins::real();
    for (os, arch) in [
        ("linux", "x86_64"),
        ("linux", "aarch64"),
        ("macos", "x86_64"),
        ("macos", "aarch64"),
        ("windows", "x86_64"),
        ("windows", "aarch64"),
    ] {
        let s = Setup::new("/d", "/c").with_overrides(Overrides::default()).with_platform(Platform::new(os, arch));
        assert!(s.llama_unavailable().is_none(), "{os} {arch}");
        assert!(real.uv_assets.contains_key(&Platform::new(os, arch).key()));
    }
}

#[test]
fn a_llama_cpp_an_earlier_hydor_unpacked_is_taken() {
    let f = fixture("r1111111111111111");
    let h = f.dir.path().join("hydor-data/suggest/llama/b1");
    fs::create_dir_all(&h).unwrap();
    fs::write(h.join(exe("llama-server")), b"hydor's").unwrap();
    fs::write(h.join("libx.so"), b"x").unwrap();
    let s = f.setup.clone().with_hydor_llama(Some(h.clone()));
    s.prepare_llama(|_| {}, &Cancel::new()).unwrap();
    assert!(f.server.hits().is_empty());
    assert_eq!(fs::read(s.llama_binary().unwrap()).unwrap(), b"hydor's");
    assert!(h.join(exe("llama-server")).exists(), "Hydor's own is left");
}

#[test]
fn python_is_where_the_system_puts_it() {
    let s = Setup::new("/d", "/c").with_overrides(Overrides::default()).with_platform(Platform::new("windows", "x86_64"));
    assert_eq!(s.python_path(), PathBuf::from("/d").join("venv").join("Scripts").join("python.exe"));
    assert_eq!(s.gpu_python_path(), PathBuf::from("/d").join("venv-gpu").join("Scripts").join("python.exe"));
    let s = Setup::new("/d", "/c").with_overrides(Overrides::default()).with_platform(Platform::new("linux", "x86_64"));
    assert_eq!(s.python_path(), PathBuf::from("/d/venv/bin/python"));
}

#[test]
fn uv_is_downloaded_unpacked_and_runs() {
    let f = fixture("r1111111111111111");
    let s = &f.setup;
    assert!(s.uv().is_none());
    let lines = Lines::default();
    s.prepare_uv(lines.sink(), &Cancel::new()).unwrap();
    let uv = s.uv().unwrap();
    assert_eq!(uv, f.data.join("uv").join("9.9.9").join(exe("uv")));
    assert!(lines.has("Downloading uv: ") && lines.has("Unpacking uv"), "{:?}", lines.all());
    #[cfg(unix)]
    {
        let out = std::process::Command::new(&uv).output().unwrap();
        assert!(String::from_utf8_lossy(&out.stdout).contains("uv 9.9.9"));
    }
}

#[test]
fn two_calls_for_the_same_thing_are_one_download() {
    let f = fixture("r1111111111111111");
    f.server.set("/test/gguf/resolve/gggggggggggggggggggg/m-q8.gguf", Route::Slow { body: gguf_body(8), chunk: 20_000, ms: 60 });
    let (l1, l2) = (Lines::default(), Lines::default());
    let setup = &f.setup;
    let results: Vec<_> = std::thread::scope(|sc| {
        let a = sc.spawn(|| setup.prepare_gguf(Quant::Q8, l1.sink(), &Cancel::new()));
        std::thread::sleep(Duration::from_millis(150));
        let b = sc.spawn(|| setup.prepare_gguf(Quant::Q8, l2.sink(), &Cancel::new()));
        vec![a.join().unwrap(), b.join().unwrap()]
    });
    assert_eq!(results, [Ok(()), Ok(())]);
    assert_eq!(f.server.hits().len(), 1, "one request for two callers");
    assert!(
        l1.has("Downloading the language model: ") && l2.has("Downloading the language model: "),
        "both hear it: {:?} {:?}",
        l1.all(),
        l2.all()
    );
    // A failure is both's.
    let f = fixture("r1111111111111111");
    f.server.set("/test/gguf/resolve/gggggggggggggggggggg/m-q4.gguf", Route::Status(503));
    let results: Vec<_> = std::thread::scope(|sc| {
        let hs: Vec<_> = (0..3).map(|_| sc.spawn(|| f.setup.prepare_gguf(Quant::Q4, |_| {}, &Cancel::new()))).collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    assert!(results.iter().all(|r| r.as_ref().unwrap_err().to_string().contains("503")), "{results:?}");
}

#[test]
fn a_waiting_caller_can_stop_waiting_and_a_stopped_one_is_taken_over() {
    let f = fixture("r1111111111111111");
    f.server.set("/test/gguf/resolve/gggggggggggggggggggg/m-q8.gguf", Route::Slow { body: gguf_body(8), chunk: 10_000, ms: 80 });
    let leader_cancel = Cancel::new();
    let setup = &f.setup;
    let (r_leader, r_second, r_third) = std::thread::scope(|sc| {
        let lc = leader_cancel.clone();
        let a = sc.spawn(move || setup.prepare_gguf(Quant::Q8, |_| {}, &lc));
        std::thread::sleep(Duration::from_millis(200));
        let waiter_cancel = Cancel::new();
        let wc = waiter_cancel.clone();
        let b = sc.spawn(move || setup.prepare_gguf(Quant::Q8, |_| {}, &wc));
        let c = sc.spawn(|| setup.prepare_gguf(Quant::Q8, |_| {}, &Cancel::new()));
        std::thread::sleep(Duration::from_millis(200));
        waiter_cancel.cancel(); // the second stops waiting, and only it
        let second = b.join().unwrap();
        leader_cancel.cancel(); // the one doing it is stopped: the third (not cancelled) takes its place
        (a.join().unwrap(), second, c.join().unwrap())
    });
    assert_eq!(r_second, Err(SetupError::Stopped));
    assert_eq!(r_leader, Err(SetupError::Stopped));
    assert_eq!(r_third, Ok(()), "a caller that did not cancel does it again");
    assert_eq!(fs::read(f.setup.gguf_path(Quant::Q8).unwrap()).unwrap(), gguf_body(8));
}

#[cfg(unix)]
#[test]
fn a_cancel_kills_the_child_and_a_real_one_leaves_the_part_for_the_next_time() {
    // A child that says nothing and sleeps: the cancel must end it.
    let f = fixture("r1111111111111111");
    let pidfile = f.dir.path().join("pid");
    let prog = f.dir.path().join("child.sh");
    script(&prog, &format!("read plan\necho $$ > '{}'\nexec sleep 60", pidfile.display()));
    let s = f.setup.clone().with_fetch(grayling_fetch::FetchCommand::new(&prog));
    let cancel = Cancel::new();
    let t = std::time::Instant::now();
    let sr = &s;
    let res = std::thread::scope(|sc| {
        let c = cancel.clone();
        let h = sc.spawn(move || sr.prepare_gguf(Quant::Q8, |_| {}, &c));
        for _ in 0..200 {
            if fs::read_to_string(&pidfile).is_ok_and(|t| !t.trim().is_empty()) {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(alive(fs::read_to_string(&pidfile).unwrap().trim()), "the child runs");
        cancel.cancel();
        h.join().unwrap()
    });
    assert_eq!(res, Err(SetupError::Stopped));
    assert!(t.elapsed() < Duration::from_secs(5));
    let pid = fs::read_to_string(&pidfile).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    assert!(!alive(pid.trim()), "the child is gone");

    // The real child, stopped in the middle of the language model: the part stays, and the next call goes on from it.
    let f = fixture("r1111111111111111");
    f.server.set("/test/gguf/resolve/gggggggggggggggggggg/m-q8.gguf", Route::Slow { body: gguf_body(8), chunk: 20_000, ms: 100 });
    let cancel = Cancel::new();
    let lines = Lines::default();
    let setup = &f.setup;
    let r = std::thread::scope(|sc| {
        let c = cancel.clone();
        let l = lines.sink();
        let h = sc.spawn(move || setup.prepare_gguf(Quant::Q8, l, &c));
        std::thread::sleep(Duration::from_millis(500));
        cancel.cancel();
        h.join().unwrap()
    });
    assert_eq!(r, Err(SetupError::Stopped));
    let part = f.setup.gguf_dir().join("m-q8.gguf.part");
    let kept = fs::metadata(&part).unwrap().len();
    assert!(kept > 0 && kept < 200_008, "{kept}");
    f.server.set("/test/gguf/resolve/gggggggggggggggggggg/m-q8.gguf", Route::File(gguf_body(8)));
    f.server.clear();
    f.setup.prepare_gguf(Quant::Q8, |_| {}, &Cancel::new()).unwrap();
    assert_eq!(f.server.hits()[0].header("range").map(str::to_string), Some(format!("bytes={kept}-")), "it went on from where it stopped");
    assert_eq!(fs::read(f.setup.gguf_path(Quant::Q8).unwrap()).unwrap(), gguf_body(8));
}

#[cfg(unix)]
#[test]
fn a_child_that_cannot_start_or_dies_without_a_word_is_an_error_that_says_so() {
    let f = fixture("r1111111111111111");
    let s = f.setup.clone().with_fetch(grayling_fetch::FetchCommand::new("/nonexistent/grayling"));
    let e = s.prepare_gguf(Quant::Q8, |_| {}, &Cancel::new()).unwrap_err();
    assert!(e.to_string().contains("could not be started"), "{e}");
    let prog = f.dir.path().join("dies.sh");
    script(&prog, "read plan\necho 'segfault, or so' >&2\nexit 7");
    let s = f.setup.clone().with_fetch(grayling_fetch::FetchCommand::new(&prog));
    let e = s.prepare_gguf(Quant::Q8, |_| {}, &Cancel::new()).unwrap_err();
    let t = e.to_string();
    assert!(t.contains("ended without finishing") && t.contains("exit status: 7") && t.contains("segfault"), "{t}");
    // One that says it failed.
    let prog = f.dir.path().join("fails.sh");
    script(&prog, "read plan\necho '{\"error\":\"The disk is on fire\"}'\nexit 1");
    let s = f.setup.clone().with_fetch(grayling_fetch::FetchCommand::new(&prog));
    assert_eq!(s.prepare_gguf(Quant::Q8, |_| {}, &Cancel::new()), Err(SetupError::failed("The disk is on fire")));
    // A flight that failed is over: the next call tries again.
    assert!(f.setup.prepare_gguf(Quant::Q8, |_| {}, &Cancel::new()).is_ok());
}

#[test]
fn the_overrides_come_from_the_environment_variables() {
    let o = Overrides::from_lookup(|k| {
        Some(
            match k {
                "GRAYLING_MODEL_DIR" => "/m",
                "GRAYLING_GGUF" => "/g.gguf",
                "GRAYLING_LLAMA_SERVER" => "/l",
                "GRAYLING_PYTHON" => "/p",
                "HF_ENDPOINT" => "https://mirror.example",
                _ => "",
            }
            .to_string(),
        )
    });
    assert_eq!(o.model_dir, Some("/m".into()));
    assert_eq!(o.gguf, Some("/g.gguf".into()));
    assert_eq!(o.llama_server, Some("/l".into()));
    assert_eq!(o.python, Some("/p".into()));
    assert_eq!(o.hf_endpoint.as_deref(), Some("https://mirror.example"));
    let none = Overrides::from_lookup(|_| Some(String::new()));
    assert!(none.model_dir.is_none() && none.hf_endpoint.is_none());
}

#[test]
fn hydors_cache_is_where_hydor_keeps_it() {
    use grayling_fetch::setup::hydor_cache_dir;
    let p = hydor_cache_dir(&Platform::new("linux", "x86_64")).unwrap();
    assert!(p.ends_with("hydor/suggest"), "{p:?}");
    let p = hydor_cache_dir(&Platform::new("macos", "aarch64")).unwrap();
    assert!(p.ends_with("Library/Caches/hydor/suggest"), "{p:?}");
    if let Some(p) = hydor_cache_dir(&Platform::new("windows", "x86_64")) {
        assert!(p.ends_with("hydor/cache/suggest") || p.ends_with("hydor\\cache\\suggest"), "{p:?}");
    }
}

#[test]
fn setup_can_be_shared_between_threads() {
    fn is<T: Send + Sync + Clone + 'static>() {}
    is::<Setup>();
    is::<Cancel>();
}

/// An earlier Hydor's cache folder with the small model of `rev` and the language model's Q8 file.
fn hydor_models(f: &Fixture, rev: &str) -> PathBuf {
    let hydor = f.dir.path().join("hydor-cache");
    let old = hydor.join("hydor-suggest-49m-aaaaaaaaaaaa");
    for (n, b) in small_model(rev) {
        fs::create_dir_all(old.dir_of(&n)).unwrap();
        fs::write(old.join(&n), b).unwrap();
    }
    let g = hydor.join("qwen3.5-0.8b-base-bbbbbbbbbbbb");
    fs::create_dir_all(&g).unwrap();
    fs::write(g.join("m-q8.gguf"), gguf_body(8)).unwrap();
    hydor
}

#[test]
fn what_was_hashed_once_is_not_hashed_again_unless_the_file_changes() {
    let f = fixture("r1111111111111111");
    let hydor = hydor_models(&f, "r1111111111111111");
    let s = &f.setup;
    let a = s.adopt_models(&hydor);
    a.later.unwrap().join().unwrap();
    assert!(s.ready() && s.gguf_path(Quant::Q8).is_some());
    let record = f.cache.join(".verified.json");
    assert!(record.is_file(), "the hashes are remembered in a small file of the cache");
    assert!(fs::metadata(&record).unwrap().len() < 4096);
    let old = hydor.join("hydor-suggest-49m-aaaaaaaaaaaa");
    let g = hydor.join("qwen3.5-0.8b-base-bbbbbbbbbbbb/m-q8.gguf");
    // The files are taken away from the cache (a new data folder, or an update) and brought in again: not hashed again. To show it, the
    // source's bytes are changed in place to others of the same size with the same time: only a hash would notice, and none is taken.
    fs::remove_dir_all(s.release_dir()).unwrap();
    fs::remove_dir_all(s.gguf_dir()).unwrap();
    let time = fs::metadata(old.join("a.bin")).unwrap().modified().unwrap();
    let gtime = fs::metadata(&g).unwrap().modified().unwrap();
    let rewrite = |p: &Path, t: std::time::SystemTime| {
        let len = fs::metadata(p).unwrap().len() as usize;
        let file = fs::OpenOptions::new().write(true).open(p).unwrap();
        use std::io::Write;
        (&file).write_all(&vec![b'Z'; len]).unwrap();
        file.set_modified(t).unwrap();
    };
    rewrite(&old.join("a.bin"), time);
    rewrite(&g, gtime);
    let a = s.adopt_models(&hydor);
    a.later.unwrap().join().unwrap();
    assert!(s.ready(), "remembered by its size, its time and its inode: not looked at again");
    assert!(s.gguf_path(Quant::Q8).is_some());
    // A file whose time changed is hashed again, and a different one is not taken (the remembered hash is of what was there).
    fs::remove_dir_all(s.release_dir()).unwrap();
    fs::remove_dir_all(s.gguf_dir()).unwrap();
    rewrite(&old.join("a.bin"), time + Duration::from_secs(5));
    rewrite(&g, gtime + Duration::from_secs(5));
    let a = s.adopt_models(&hydor);
    assert!(a.done.is_empty() && !s.ready(), "a file that is not the pinned one is not taken");
    assert!(a.later.unwrap().join().unwrap().is_empty());
    assert!(s.gguf_path(Quant::Q8).is_none());
    // A damaged record is no obstacle.
    fs::write(&record, "{nonsense").unwrap();
    assert!(fixture("r1111111111111111").setup.adopt_models(&f.dir.path().join("nowhere")).done.is_empty());
}

#[test]
fn a_request_for_the_language_model_waits_for_its_check_instead_of_downloading_it() {
    let f = fixture("r1111111111111111");
    let hydor = hydor_models(&f, "r1111111111111111");
    let s = &f.setup;
    let a = s.adopt_models(&hydor);
    // (Whether the thread is still at it or not, asking for the file gives the one that was adopted and asks the server for nothing.)
    s.prepare_gguf(Quant::Q8, |_| {}, &Cancel::new()).unwrap();
    assert!(s.gguf_path(Quant::Q8).is_some());
    a.later.unwrap().join().unwrap();
    assert!(f.server.hits().is_empty(), "{:?}", f.server.hits().len());
}

#[test]
fn llama_cpp_is_copied_from_an_earlier_hydors_folder_never_moved_whatever_it_is_reached_through() {
    let f = fixture("r1111111111111111");
    let s = &f.setup;
    let live = f.dir.path().join("live/suggest/llama");
    let tag = s.pins().llama_tag.clone();
    fs::create_dir_all(live.join(&tag)).unwrap();
    fs::write(live.join(&tag).join(exe("llama-server")), "#!/bin/sh\n").unwrap();
    fs::write(live.join(&tag).join("libx.so.1"), "x").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("libx.so.1", live.join(&tag).join("libx.so")).unwrap();
    fs::create_dir_all(live.join("b0")).unwrap();
    fs::write(live.join(format!("b0/{}", exe("llama-server"))), "old").unwrap();
    // Reached through a link, as in the scratch folder that taught this.
    let scratch = f.dir.path().join("scratch/suggest");
    fs::create_dir_all(&scratch).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&live, scratch.join("llama")).unwrap();
    #[cfg(unix)]
    let given = scratch.join("llama");
    #[cfg(not(unix))]
    let given = live.clone();
    let before = (names(&live), names(&live.join(&tag)));
    // A leftover of a crash: a half-made copy beside the place.
    let mut partial = s.llama_folder().into_os_string();
    partial.push(".partial");
    fs::create_dir_all(&partial).unwrap();
    fs::write(PathBuf::from(&partial).join(exe("llama-server")), "half").unwrap();
    assert_eq!(s.adopt_llama(&given), Ok(true));
    assert_eq!(fs::read_to_string(s.llama_folder().join(exe("llama-server"))).unwrap(), "#!/bin/sh\n");
    assert!(s.llama_binary().is_some());
    #[cfg(unix)]
    assert_eq!(fs::read_link(s.llama_folder().join("libx.so")).unwrap(), PathBuf::from("libx.so.1"), "links inside are made again");
    assert!(!PathBuf::from(&partial).exists());
    assert_eq!(before, (names(&live), names(&live.join(&tag))), "what it came from is as it was");
    #[cfg(unix)]
    {
        assert_eq!(ino(&s.llama_folder().join(exe("llama-server"))), ino(&live.join(&tag).join(exe("llama-server"))), "linked, not copied");
        assert!(fs::symlink_metadata(scratch.join("llama")).unwrap().file_type().is_symlink());
    }
    // There is a build already: nothing is done. A folder with other builds only is nothing.
    assert_eq!(s.adopt_llama(&given), Ok(false));
    let g = fixture("r1111111111111111");
    let other = g.dir.path().join("other");
    fs::create_dir_all(other.join("b0")).unwrap();
    fs::write(other.join(format!("b0/{}", exe("llama-server"))), "old").unwrap();
    assert_eq!(g.setup.adopt_llama(&other), Ok(false));
    assert!(g.setup.llama_binary().is_none());
}

#[test]
fn the_word_list_comes_with_the_small_model_and_a_failure_to_get_it_stops_nothing() {
    let f = fixture_with("r1111111111111111", true);
    let s = &f.setup;
    assert!(s.words_path().is_none() && s.words_missing());
    s.prepare_release(|_| {}, &Cancel::new()).unwrap();
    assert!(s.ready());
    assert_eq!(s.words_path(), Some(s.release_dir().join("words.bin")));
    assert_eq!(fs::read(s.release_dir().join("words.bin")).unwrap(), words_body());
    assert!(!s.words_missing());
    assert!(f.server.hits().iter().any(|h| h.path.ends_with(&format!("{WORDS_REV}/words.bin"))));
    // not on the server: the model is whole and ready all the same, and the list is told as missing
    let g = fixture_with("r2222222222222222", true);
    g.server.set(&format!("/test/small/resolve/{WORDS_REV}/words.bin"), Route::Status(404));
    g.setup.prepare_release(|_| {}, &Cancel::new()).unwrap();
    assert!(g.setup.ready());
    assert!(g.setup.words_path().is_none() && g.setup.words_missing());
}

#[test]
fn a_model_that_is_there_without_the_word_list_gets_it_later_and_a_new_release_takes_the_old_ones_copy() {
    // a model downloaded before the list was published
    let f = fixture("r1111111111111111");
    f.setup.prepare_release(|_| {}, &Cancel::new()).unwrap();
    assert!(f.setup.ready());
    let dir = f.setup.release_dir();
    // the list is published now: the same folder, and the model is not downloaded again
    let mut pins = f.setup.pins().clone();
    pins.words = pin("words.bin", &words_body());
    pins.words_revision = WORDS_REV.into();
    f.server.set(&format!("/test/small/resolve/{WORDS_REV}/words.bin"), Route::File(words_body()));
    let later = f.setup.clone().with_pins(pins.clone());
    assert!(later.ready() && later.words_missing());
    f.server.clear();
    later.prepare_words(|_| {}, &Cancel::new()).unwrap();
    assert_eq!(fs::read(dir.join("words.bin")).unwrap(), words_body());
    assert_eq!(f.server.hits().len(), 1, "only the list is downloaded");
    // a newer release folder links the file of the older one: no request
    let mut newer = pins;
    newer.small_revision = "r3333333333333333".into();
    let (files3, bodies3) = small_pins("r3333333333333333");
    newer.small_files = files3;
    newer.small_needs = newer.small_files.iter().map(|f| f.name.clone()).collect();
    for (n, b) in bodies3 {
        f.server.set(&format!("/test/small/resolve/r3333333333333333/{n}"), Route::File(b));
    }
    let n3 = f.setup.clone().with_pins(newer);
    f.server.clear();
    n3.prepare_release(|_| {}, &Cancel::new()).unwrap();
    assert!(n3.ready() && n3.words_path().is_some());
    assert!(!f.server.hits().iter().any(|h| h.path.ends_with("words.bin")), "taken from the older folder");
}

#[test]
fn nothing_is_asked_for_a_word_list_that_is_not_published() {
    let f = fixture("r1111111111111111");
    assert!(!f.setup.words_missing());
    f.setup.prepare_release(|_| {}, &Cancel::new()).unwrap();
    assert!(f.server.hits().iter().all(|h| !h.path.ends_with("words.bin")));
    assert!(f.setup.words_path().is_none());
    f.setup.prepare_words(|_| {}, &Cancel::new()).unwrap();
}

#[test]
fn a_language_model_file_put_at_its_place_is_taken_without_a_download_once_its_checksum_is_right() {
    let f = fixture("r1111111111111111");
    let s = &f.setup;
    // Put there by the person (a browser, `hf download`, a download manager), under the pinned name.
    let place = s.gguf_dir().join("m-q8.gguf");
    fs::create_dir_all(s.gguf_dir()).unwrap();
    fs::write(&place, gguf_body(8)).unwrap();
    f.server.clear();
    // Not known to be right until it was checked, once.
    assert!(s.gguf_path(Quant::Q8).is_none());
    s.prepare_gguf(Quant::Q8, |_| {}, &Cancel::new()).unwrap();
    assert!(f.server.hits().is_empty(), "nothing was downloaded: {:?}", f.server.hits());
    assert_eq!(s.gguf_path(Quant::Q8), Some(place.clone()));
    assert_eq!(fs::read(&place).unwrap(), gguf_body(8));
    // A copy of the program that starts later knows it without hashing it again (the check is remembered in the cache).
    assert_eq!(Setup::new(&f.data, &f.cache).with_pins(s.pins().clone()).gguf_path(Quant::Q8), Some(place));
}

#[test]
fn a_wrong_file_at_the_place_of_the_language_model_is_not_used_and_the_right_one_is_downloaded() {
    let f = fixture("r1111111111111111");
    let s = &f.setup;
    let place = s.gguf_dir().join("m-q4.gguf");
    fs::create_dir_all(s.gguf_dir()).unwrap();
    // The right size, other bytes (and a cut-short file of the wrong size, for the other size).
    let mut wrong = gguf_body(4);
    wrong[0] ^= 0xff;
    fs::write(&place, &wrong).unwrap();
    fs::write(s.gguf_dir().join("m-q8.gguf"), &gguf_body(8)[..10]).unwrap();
    assert!(s.gguf_path(Quant::Q4).is_none() && s.gguf_path(Quant::Q8).is_none());
    for q in [Quant::Q4, Quant::Q8] {
        s.prepare_gguf(q, |_| {}, &Cancel::new()).unwrap();
    }
    assert_eq!(fs::read(s.gguf_path(Quant::Q4).unwrap()).unwrap(), gguf_body(4));
    assert_eq!(fs::read(s.gguf_path(Quant::Q8).unwrap()).unwrap(), gguf_body(8));
    assert_eq!(f.server.hits().len(), 2, "each was downloaded");
    // What was there is kept aside, not deleted.
    assert_eq!(fs::read(s.gguf_dir().join("m-q4.gguf.wrong")).unwrap(), wrong);
    assert_eq!(fs::read(s.gguf_dir().join("m-q8.gguf.wrong")).unwrap(), gguf_body(8)[..10]);
}

#[test]
fn the_download_address_of_the_settings_wins_over_hf_endpoint_and_is_used_by_the_next_download() {
    let f = fixture("r1111111111111111");
    let other = Server::start(&[("/test/gguf/resolve/gggggggggggggggggggg/m-q4.gguf", Route::File(gguf_body(4)))]);
    let s = &f.setup;
    s.set_mirror(&format!("{}/", other.base()));
    s.prepare_gguf(Quant::Q4, |_| {}, &Cancel::new()).unwrap();
    assert!(f.server.hits().is_empty(), "the variable's address was not asked: {:?}", f.server.hits());
    assert_eq!(other.hits().len(), 1);
    assert_eq!(fs::read(s.gguf_path(Quant::Q4).unwrap()).unwrap(), gguf_body(4));
    // Empty: the variable's address again.
    s.set_mirror("");
    s.prepare_gguf(Quant::Q8, |_| {}, &Cancel::new()).unwrap();
    assert_eq!(f.server.hits().len(), 1);
}

/// The guide tells people who bring the file themselves its name, its checksum and its folder: they must be the pinned ones.
#[test]
fn the_guide_names_the_pinned_language_model_files() {
    let guide = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/using.md")).unwrap();
    let p = Pins::real();
    for f in [&p.gguf_q8, &p.gguf_q4] {
        assert!(guide.contains(&format!("{}/resolve/{}/{}", p.gguf_repo, p.gguf_revision, f.from)), "{}", f.from);
        assert!(guide.contains(&f.sha256), "the SHA-256 of {}", f.name);
    }
    let folder = Setup::new("data", "cache").gguf_dir();
    assert!(guide.contains(&*folder.file_name().unwrap().to_string_lossy()), "{}", folder.display());
}
