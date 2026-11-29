//! The private Python: uv is a script that writes down what it was asked, so nothing is installed and nothing touches the network.
#![cfg(unix)]

mod common;
use common::*;
use grayling_fetch::pins::{HYDOR_SUGGEST_TORCH_PACKAGES, HYDOR_TRAIN_PACKAGES, LEARN_PACKAGES};
use grayling_fetch::python::{tag_suits, valid_tag, wheel_tag};
use grayling_fetch::{Cancel, FetchCommand, Overrides, Platform, Setup, SetupError};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

struct Py {
    dir: tempfile::TempDir,
    data: PathBuf,
    setup: Setup,
    record: PathBuf,
    flag_fail: PathBuf,
    flag_slow: PathBuf,
}

/// A fake uv: records its arguments and the folders it was told to use; `venv` makes a python that runs; `fail` makes it fail; `slow`
/// makes it wait (its pid is written down).
fn py() -> Py {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let record = dir.path().join("record");
    let (flag_fail, flag_slow) = (dir.path().join("FAIL"), dir.path().join("SLOW"));
    let uv = data.join("uv").join("9.9.9").join("uv");
    script(
        &uv,
        &format!(
            r#"echo "ARGS $*" >> '{rec}'
echo "ENV $UV_CACHE_DIR $UV_PYTHON_INSTALL_DIR $UV_NO_CONFIG" >> '{rec}'
if [ -e '{fail}' ]; then echo "error: no network" >&2; echo "dns failure for pypi" >&2; exit 2; fi
if [ -e '{slow}' ]; then echo $$ > '{pid}'; exec sleep 60; fi
if [ "$1" = venv ]; then
  for a; do d="$a"; done
  mkdir -p "$d/bin"
  printf '#!/bin/sh\nexit 0\n' > "$d/bin/python"
  chmod +x "$d/bin/python"
fi
exit 0"#,
            rec = record.display(),
            fail = flag_fail.display(),
            slow = flag_slow.display(),
            pid = dir.path().join("uv.pid").display()
        ),
    );
    let mut pins = grayling_fetch::pins::Pins::real();
    pins.uv_version = "9.9.9".into();
    let setup = Setup::new(&data, dir.path().join("cache"))
        .with_fetch(FetchCommand::new(BIN))
        .with_pins(pins)
        .with_overrides(Overrides::default())
        .with_platform(Platform::new("linux", "x86_64"))
        .with_hydor_cache(None);
    Py { dir, data, setup, record, flag_fail, flag_slow }
}

impl Py {
    fn calls(&self) -> Vec<String> {
        fs::read_to_string(&self.record).unwrap_or_default().lines().filter_map(|l| l.strip_prefix("ARGS ")).map(String::from).collect()
    }
    fn envs(&self) -> Vec<String> {
        fs::read_to_string(&self.record).unwrap_or_default().lines().filter_map(|l| l.strip_prefix("ENV ")).map(String::from).collect()
    }
    fn marker(&self, venv: &str) -> Option<String> {
        fs::read_to_string(self.data.join(venv).join(".packages")).ok()
    }
}

fn hydor_venv(dir: &Path, marker: &str, python_ok: bool) {
    fs::create_dir_all(dir.join("bin")).unwrap();
    script(&dir.join("bin").join("python"), if python_ok { "exit 0" } else { "echo 'ModuleNotFoundError: torch' >&2; exit 1" });
    fs::write(dir.join(".packages"), marker).unwrap();
}

#[test]
fn the_environment_is_made_with_uv_only_and_pytorch_comes_from_its_cpu_index() {
    let p = py();
    let lines = Lines::default();
    assert!(!p.setup.python_ready());
    p.setup.prepare_python(lines.sink(), &Cancel::new()).unwrap();
    let venv = p.data.join("venv");
    let python = venv.join("bin/python");
    let calls = p.calls();
    assert_eq!(calls.len(), 3, "{calls:?}");
    assert_eq!(calls[0], format!("venv --quiet --managed-python --python 3.12 {}", venv.display()));
    assert_eq!(
        calls[1],
        format!("pip install --quiet --python {} --index-url https://download.pytorch.org/whl/cpu torch>=2.4", python.display())
    );
    assert_eq!(calls[2], format!("pip install --quiet --python {} tokenizers>=0.20 numpy safetensors>=0.4", python.display()));
    // uv's cache and the Pythons it downloads stay in the data folder; the user's uv.toml does not matter.
    assert!(
        p.envs().iter().all(|e| *e == format!("{} {} 1", p.data.join("uv-cache").display(), p.data.join("python").display())),
        "{:?}",
        p.envs()
    );
    assert_eq!(p.marker("venv").as_deref(), Some(LEARN_PACKAGES));
    assert!(!venv.join(".building").exists());
    assert!(p.setup.python_ready());
    assert_eq!(p.setup.python_path(), python);
    for l in
        ["Making a private Python environment", "Installing PyTorch (CPU) for learning, about 200 MB", "Installing the tokenizer and NumPy"]
    {
        assert!(lines.has(l), "{l}: {:?}", lines.all());
    }
    // Made already: uv is not asked again.
    p.setup.prepare_python(|_| {}, &Cancel::new()).unwrap();
    assert_eq!(p.calls().len(), 3);
}

#[test]
fn on_a_mac_pytorch_comes_from_pypi_and_on_an_intel_mac_there_is_none() {
    let p = py();
    let s = p.setup.clone().with_platform(Platform::new("macos", "aarch64"));
    s.prepare_python(|_| {}, &Cancel::new()).unwrap();
    assert!(p.calls()[1].ends_with("torch>=2.4") && !p.calls()[1].contains("--index-url"), "{:?}", p.calls());
    let q = py();
    let s = q.setup.clone().with_platform(Platform::new("macos", "x86_64"));
    let why = s.learning_unavailable().unwrap();
    assert!(why.contains("Mac with an Intel processor") && why.contains("PyTorch"), "{why}");
    assert_eq!(s.prepare_python(|_| {}, &Cancel::new()), Err(SetupError::Failed(why)));
    assert!(s.prepare_gpu_python("cu126", |_| {}, &Cancel::new()).unwrap_err().to_string().contains("CUDA"));
    assert!(q.calls().is_empty());
    // A Python of one's own is used as it is, on any system.
    let own = q.dir.path().join("my-python");
    fs::write(&own, b"").unwrap();
    let s = s.with_overrides(Overrides { python: Some(own.clone()), ..Default::default() });
    assert!(s.learning_unavailable().is_none() && s.python_ready() && s.gpu_python_ready("cu126"));
    assert_eq!(s.python_path(), own);
    s.prepare_python(|_| {}, &Cancel::new()).unwrap();
    let s = s.with_overrides(Overrides { python: Some(q.dir.path().join("nope")), ..Default::default() });
    assert!(s.prepare_python(|_| {}, &Cancel::new()).unwrap_err().to_string().contains("GRAYLING_PYTHON"));
    assert!(q.calls().is_empty());
}

#[test]
fn the_graphics_cards_environment_is_its_own_with_the_cuda_build() {
    let p = py();
    p.setup.prepare_gpu_python("cu126", |_| {}, &Cancel::new()).unwrap();
    let python = p.data.join("venv-gpu/bin/python");
    let calls = p.calls();
    assert_eq!(calls[0], format!("venv --quiet --managed-python --python 3.12 {}", p.data.join("venv-gpu").display()));
    assert_eq!(
        calls[1],
        format!("pip install --quiet --python {} --index-url https://download.pytorch.org/whl/cu126 torch>=2.4", python.display())
    );
    assert_eq!(p.marker("venv-gpu").unwrap(), format!("{LEARN_PACKAGES} cu126"));
    assert!(
        p.setup.gpu_python_ready("cu126") && p.setup.gpu_python_ready("cu128") && !p.setup.gpu_python_ready("cu124"),
        "a build for an older CUDA than the driver's suits; a newer does not"
    );
    assert!(!p.setup.python_ready(), "the processor's environment is another");
    let n = p.calls().len();
    p.setup.prepare_gpu_python("cu128", |_| {}, &Cancel::new()).unwrap();
    assert_eq!(p.calls().len(), n, "cu126 suits a driver of cu128");
    // A newer driver than the one this was made for is no reason to make it again; an older one is, and the old environment goes.
    let lines = Lines::default();
    p.setup.prepare_gpu_python("cu124", lines.sink(), &Cancel::new()).unwrap();
    assert!(lines.has("Removing the graphics card environment an older version made"), "{:?}", lines.all());
    assert_eq!(p.marker("venv-gpu").unwrap(), format!("{LEARN_PACKAGES} cu124"));
    assert!(p.calls().last().unwrap().contains("tokenizers>=0.20"));
    assert!(p.setup.prepare_gpu_python("../evil", |_| {}, &Cancel::new()).unwrap_err().to_string().contains("not a CUDA build"));
    assert!(valid_tag("cu126") && !valid_tag("cpu") && !valid_tag("cu12x") && !valid_tag("cu126/../x"));
}

#[test]
fn tags() {
    assert_eq!(wheel_tag((12, 4)), Some("cu124"));
    assert_eq!(wheel_tag((12, 5)), Some("cu124"));
    assert_eq!(wheel_tag((13, 0)), Some("cu130"));
    assert_eq!(wheel_tag((11, 7)), None);
    assert!(tag_suits("cu121", "cu126") && tag_suits("cu126", "cu126") && !tag_suits("cu128", "cu126") && !tag_suits("cpu", "cu126"));
}

#[test]
fn what_is_there_is_kept_rather_than_made_again() {
    // An environment an earlier Hydor made (its marker is one that is added to): kept, its pieces checked, and now ours.
    let p = py();
    let venv = p.data.join("venv");
    hydor_venv(&venv, HYDOR_SUGGEST_TORCH_PACKAGES, true);
    let lines = Lines::default();
    p.setup.prepare_python(lines.sink(), &Cancel::new()).unwrap();
    assert!(p.calls().iter().all(|c| !c.starts_with("venv ")), "not made again: {:?}", p.calls());
    assert_eq!(p.calls().len(), 2);
    assert_eq!(p.marker("venv").as_deref(), Some(LEARN_PACKAGES));
    assert!(!lines.has("Removing"), "{:?}", lines.all());
    // A stopped set-up (the building mark is this one's): carries on.
    let q = py();
    hydor_venv(&q.data.join("venv"), "", true);
    fs::remove_file(q.data.join("venv/.packages")).unwrap();
    fs::write(q.data.join("venv/.building"), LEARN_PACKAGES).unwrap();
    q.setup.prepare_python(|_| {}, &Cancel::new()).unwrap();
    assert!(q.calls().iter().all(|c| !c.starts_with("venv ")), "{:?}", q.calls());
    assert_eq!(q.marker("venv").as_deref(), Some(LEARN_PACKAGES));
    // Another marker altogether: taken away and made again.
    let r = py();
    hydor_venv(&r.data.join("venv"), "something/else", true);
    fs::write(r.data.join("venv/leftover"), "x").unwrap();
    let lines = Lines::default();
    r.setup.prepare_python(lines.sink(), &Cancel::new()).unwrap();
    assert!(lines.has("Removing the environment an older version made"), "{:?}", lines.all());
    assert!(r.calls()[0].starts_with("venv "), "{:?}", r.calls());
    assert!(!r.data.join("venv/leftover").exists());
}

#[test]
fn a_failed_install_says_what_uv_said_and_the_next_try_carries_on() {
    let p = py();
    fs::create_dir_all(&p.data).unwrap();
    fs::write(&p.flag_fail, "").unwrap();
    let e = p.setup.prepare_python(|_| {}, &Cancel::new()).unwrap_err().to_string();
    assert!(e.starts_with("Making a private Python environment failed: "), "{e}");
    assert!(e.contains("no network") && e.contains("dns failure"), "{e}");
    assert!(!p.setup.python_ready());
    fs::remove_file(&p.flag_fail).unwrap();
    // The venv is made (a python exists) once uv works; then the packages.
    p.setup.prepare_python(|_| {}, &Cancel::new()).unwrap();
    assert!(p.setup.python_ready());
    // A failure in the middle: the building mark stays, the packages mark is not written, and the venv is not made again.
    let q = py();
    q.setup.prepare_python(|_| {}, &Cancel::new()).unwrap();
    let python = q.data.join("venv/bin/python");
    fs::remove_file(q.data.join("venv/.packages")).unwrap();
    fs::write(q.data.join("venv/.building"), LEARN_PACKAGES).unwrap();
    fs::write(&q.flag_fail, "").unwrap();
    let n = q.calls().len();
    let e = q.setup.prepare_python(|_| {}, &Cancel::new()).unwrap_err().to_string();
    assert!(e.starts_with("Installing PyTorch (CPU) for learning, about 200 MB failed"), "{e}");
    assert!(q.data.join("venv/.building").exists() && q.marker("venv").is_none() && python.exists());
    assert_eq!(q.calls().len(), n + 1, "it did not try the venv again");
    // After a failure the next call tries again (the flight is over).
    fs::remove_file(&q.flag_fail).unwrap();
    q.setup.prepare_python(|_| {}, &Cancel::new()).unwrap();
    assert!(q.setup.python_ready());
}

#[test]
fn two_calls_are_one_build_and_a_cancel_stops_uv() {
    let p = py();
    let setup = &p.setup;
    std::thread::scope(|sc| {
        let a = sc.spawn(|| setup.prepare_python(|_| {}, &Cancel::new()));
        let b = sc.spawn(|| setup.prepare_python(|_| {}, &Cancel::new()));
        assert_eq!((a.join().unwrap(), b.join().unwrap()), (Ok(()), Ok(())));
    });
    assert_eq!(p.calls().iter().filter(|c| c.starts_with("venv ")).count(), 1, "{:?}", p.calls());

    let q = py();
    fs::write(&q.flag_slow, "").unwrap();
    let cancel = Cancel::new();
    let setup = &q.setup;
    let pid_file = q.dir.path().join("uv.pid");
    let r = std::thread::scope(|sc| {
        let c = cancel.clone();
        let h = sc.spawn(move || setup.prepare_python(|_| {}, &c));
        for _ in 0..200 {
            if fs::read_to_string(&pid_file).is_ok_and(|t| !t.trim().is_empty()) {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        cancel.cancel();
        h.join().unwrap()
    });
    assert_eq!(r, Err(SetupError::Stopped));
    let pid = fs::read_to_string(&pid_file).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    assert!(!alive(pid.trim()), "uv is gone");
}

#[test]
fn an_environment_an_earlier_hydor_made_is_taken_over_when_its_python_still_runs() {
    let p = py();
    let hydor = p.dir.path().join("hydor-data/suggest/venv");
    hydor_venv(&hydor, HYDOR_TRAIN_PACKAGES, true);
    assert_eq!(p.setup.adopt_venv(&hydor), Ok(true));
    assert!(!hydor.exists(), "renamed into place");
    assert_eq!(p.marker("venv").as_deref(), Some(LEARN_PACKAGES));
    assert!(p.setup.python_ready());
    p.setup.prepare_python(|_| {}, &Cancel::new()).unwrap();
    assert!(p.calls().is_empty(), "nothing needed: {:?}", p.calls());
    // Only where there is none.
    let again = p.dir.path().join("hydor-data/suggest/venv2");
    hydor_venv(&again, HYDOR_TRAIN_PACKAGES, true);
    assert_eq!(p.setup.adopt_venv(&again), Ok(false));
    assert!(again.exists());

    // PyTorch there: the suggestion environment with PyTorch added counts; without PyTorch (its python does not import it) it does not.
    let q = py();
    let a = q.dir.path().join("a");
    hydor_venv(&a, HYDOR_SUGGEST_TORCH_PACKAGES, true);
    assert_eq!(q.setup.adopt_venv(&a), Ok(true));
    let q2 = py();
    let b = q2.dir.path().join("b");
    hydor_venv(&b, HYDOR_TRAIN_PACKAGES, false);
    assert_eq!(q2.setup.adopt_venv(&b), Ok(false), "its python does not run");
    assert!(b.exists() && !q2.data.join("venv").exists());
    let c = q2.dir.path().join("c");
    hydor_venv(&c, "suggest/2 onnxruntime>=1.23 tokenizers>=0.20 numpy safetensors>=0.4", true);
    assert_eq!(q2.setup.adopt_venv(&c), Ok(false), "no PyTorch in it");
    assert_eq!(q2.setup.adopt_venv(&q2.dir.path().join("nothing")), Ok(false));
}

#[test]
fn the_graphics_cards_environment_keeps_its_cuda_tag_when_taken_over() {
    let p = py();
    let g = p.dir.path().join("hydor/venv-gpu");
    hydor_venv(&g, &format!("{HYDOR_TRAIN_PACKAGES} cu124"), true);
    assert_eq!(p.setup.adopt_gpu_venv(&g), Ok(true));
    assert_eq!(p.marker("venv-gpu").unwrap(), format!("{LEARN_PACKAGES} cu124"));
    assert!(p.setup.gpu_python_ready("cu126") && !p.setup.gpu_python_ready("cu121"));
    // The processor's environment is not the graphics card's.
    let q = py();
    let g = q.dir.path().join("g");
    hydor_venv(&g, HYDOR_TRAIN_PACKAGES, true);
    assert_eq!(q.setup.adopt_gpu_venv(&g), Ok(false), "no CUDA tag in its marker");
}

#[test]
fn a_move_that_stopped_before_the_marker_took_its_name_is_whole_on_either_side() {
    // After the rename, before the marker's: the marker made beforehand (inside the environment, under a name the older version does
    // not read) is the one that counts.
    let p = py();
    let moved = p.data.join("venv");
    hydor_venv(&moved, HYDOR_TRAIN_PACKAGES, true);
    fs::write(moved.join(".packages.new"), LEARN_PACKAGES).unwrap();
    assert!(p.setup.python_ready());
    assert_eq!(p.marker("venv").as_deref(), Some(LEARN_PACKAGES));
    assert!(!moved.join(".packages.new").exists());
    // Before the rename: the source has the extra file (a crash left it); it is not what makes the folder the older version's no more.
    let q = py();
    let from = q.dir.path().join("hydor-data/suggest/venv");
    hydor_venv(&from, HYDOR_TRAIN_PACKAGES, true);
    fs::write(from.join(".packages.new"), LEARN_PACKAGES).unwrap();
    assert_eq!(q.setup.adopt_venv(&from), Ok(true));
    assert_eq!(q.marker("venv").as_deref(), Some(LEARN_PACKAGES));
    assert!(!q.data.join("venv/.packages.new").exists() && !from.exists());
    // An environment that does not run is left where it was, as it was.
    let r = py();
    let bad = r.dir.path().join("hydor-data/suggest/venv");
    hydor_venv(&bad, HYDOR_TRAIN_PACKAGES, false);
    assert_eq!(r.setup.adopt_venv(&bad), Ok(false));
    assert_eq!(fs::read_to_string(bad.join(".packages")).unwrap(), HYDOR_TRAIN_PACKAGES);
    assert!(!bad.join(".packages.new").exists() && !r.data.join("venv").exists());
}
