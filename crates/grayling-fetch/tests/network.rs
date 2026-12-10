//! Really downloads (run with `cargo test -p grayling-fetch --test network -- --ignored --nocapture`): the 580-byte calibration.json of the
//! small model from Hugging Face, through the `grayling fetch` child, and uv for this system from GitHub, unpacked, and run.

use grayling_fetch::pins::{Pins, SMALL_MODEL_FILES, SMALL_MODEL_REPO, SMALL_MODEL_REVISION, UV_VERSION};
use grayling_fetch::{Cancel, FetchCommand, Overrides, Plan, PlanFile, Progress, Setup};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

#[test]
#[ignore = "downloads from the internet"]
fn calibration_json_and_uv_for_this_system() {
    let dir = tempfile::tempdir().unwrap();

    // 1. calibration.json, through the child, with its pinned size and SHA-256.
    let pin = SMALL_MODEL_FILES.iter().find(|f| f.name == "calibration.json").unwrap();
    assert_eq!(pin.bytes, 580);
    let dest = dir.path().join("rel").join("calibration.json");
    let plan = Plan {
        files: vec![PlanFile {
            url: format!("https://huggingface.co/{SMALL_MODEL_REPO}/resolve/{SMALL_MODEL_REVISION}/{}", pin.from),
            dest: dest.to_string_lossy().into_owned(),
            bytes: Some(pin.bytes),
            sha256: Some(pin.sha256.into()),
            unpack: None,
        }],
        stall_secs: 60,
        retry_ms: None,
    };
    let mut child = Command::new(env!("CARGO_BIN_EXE_grayling-fetch")).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    writeln!(stdin, "{}", serde_json::to_string(&plan).unwrap()).unwrap();
    let lines: Vec<Progress> =
        BufReader::new(child.stdout.take().unwrap()).lines().map(|l| Progress::parse(&l.unwrap()).unwrap()).collect();
    drop(stdin);
    assert!(child.wait().unwrap().success(), "{lines:?}");
    assert_eq!(lines.last(), Some(&Progress::Done { done: true }));
    let text = std::fs::read_to_string(&dest).unwrap();
    assert_eq!(text.len(), 580);
    let cal: serde_json::Value = serde_json::from_str(&text).unwrap();
    println!("calibration.json: {} bytes, {} plans", text.len(), cal.as_object().map(|o| o.len()).unwrap_or(0));

    // 2. uv, with the real pins, through `Setup`.
    let (data, cache) = (dir.path().join("data"), dir.path().join("cache"));
    let setup = Setup::new(&data, &cache)
        .with_fetch(FetchCommand::new(env!("CARGO_BIN_EXE_grayling-fetch")))
        .with_overrides(Overrides::default())
        .with_hydor_cache(None);
    assert_eq!(setup.pins().uv_version, UV_VERSION);
    let lines = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
    let l = lines.clone();
    setup.prepare_uv(move |d| l.lock().unwrap().push(d.to_string()), &Cancel::new()).unwrap();
    let uv = setup.uv().expect("uv is there");
    let out = Command::new(&uv).arg("--version").output().unwrap();
    let said = String::from_utf8_lossy(&out.stdout).to_string();
    println!("{} → {}", uv.display(), said.trim());
    println!("detail lines: {:?}", lines.lock().unwrap());
    assert!(out.status.success());
    assert!(said.starts_with(&format!("uv {UV_VERSION}")), "{said}");
    let _ = Pins::real();
}

/// The whole private Python for learning, for real: uv fetched, Python 3.12 downloaded by uv, PyTorch's CPU build installed (about
/// 1 GB of disk and a few minutes). Run it alone: `cargo test -p grayling-fetch --test network -- --ignored learning_environment`.
#[test]
#[ignore = "downloads Python and PyTorch (hundreds of MB)"]
fn learning_environment_for_real() {
    let dir = tempfile::tempdir().unwrap();
    let (data, cache) = (dir.path().join("data"), dir.path().join("cache"));
    let setup = Setup::new(&data, &cache)
        .with_fetch(FetchCommand::new(env!("CARGO_BIN_EXE_grayling-fetch")))
        .with_overrides(Overrides::default())
        .with_hydor_cache(None);
    let lines = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
    let l = lines.clone();
    setup
        .prepare_python(
            move |d| {
                println!("{d}");
                l.lock().unwrap().push(d.to_string())
            },
            &Cancel::new(),
        )
        .unwrap();
    assert!(setup.python_ready());
    let out = Command::new(setup.python_path()).args(["-I", "-c", "import sys, torch, tokenizers, numpy, safetensors; print(sys.version.split()[0], torch.__version__, torch.cuda.is_available())"]).output().unwrap();
    println!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).starts_with("3.12."));
}
