//! Unpacking: where things go, and what is refused.

mod common;
use common::*;
use grayling_fetch::unpack::unpack;
use std::fs;
use std::path::Path;
use std::sync::atomic::AtomicBool;

fn put(dir: &Path, name: &str, bytes: &[u8]) -> std::path::PathBuf {
    let p = dir.join(name);
    fs::write(&p, bytes).unwrap();
    p
}

fn go(archive: &Path, to: &Path, strip: usize, find: &str) -> Result<(), String> {
    unpack(archive, to, strip, find, &AtomicBool::new(false)).map_err(|e| e.to_string())
}

fn partial(to: &Path) -> std::path::PathBuf {
    let mut s = to.as_os_str().to_owned();
    s.push(".partial");
    s.into()
}

#[test]
fn a_targz_goes_where_the_program_is_found() {
    let d = tempfile::tempdir().unwrap();
    let ar = put(
        d.path(),
        "a.tar.gz",
        &targz(
            &[
                ("llama-b1/llama-server", b"#!/bin/sh\n", 0o644),
                ("llama-b1/libllama.so.1", b"lib", 0o644),
                ("llama-b1/sub/deeper/x.txt", b"x", 0o644),
                ("llama-b1/README", b"r", 0o600),
            ],
            &[("llama-b1/libllama.so", "libllama.so.1")],
        ),
    );
    let to = d.path().join("out").join("b1");
    go(&ar, &to, 0, "llama-server").unwrap();
    assert_eq!(fs::read(to.join("llama-server")).unwrap(), b"#!/bin/sh\n");
    assert_eq!(fs::read(to.join("sub/deeper/x.txt")).unwrap(), b"x");
    assert!(!partial(&to).exists(), "the stage is removed");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(to.join("llama-server")).unwrap().permissions().mode() & 0o777, 0o755, "the program runs");
        assert_eq!(fs::metadata(to.join("README")).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::read_link(to.join("libllama.so")).unwrap(), Path::new("libllama.so.1"), "a link inside the folder is kept");
        assert_eq!(fs::read(to.join("libllama.so")).unwrap(), b"lib");
    }
}

#[test]
fn strip_and_a_program_in_the_root_and_an_older_folder_is_replaced() {
    let d = tempfile::tempdir().unwrap();
    let ar = put(d.path(), "a.tar.gz", &targz(&[("top/uv", b"U", 0o644), ("top/uvx", b"X", 0o644)], &[]));
    let to = d.path().join("uv");
    fs::create_dir_all(&to).unwrap();
    fs::write(to.join("old"), b"old").unwrap();
    go(&ar, &to, 1, "uv").unwrap();
    assert_eq!(fs::read(to.join("uv")).unwrap(), b"U");
    assert!(!to.join("old").exists());
    assert!(to.join("uvx").exists());
}

#[test]
fn the_program_is_found_three_levels_down_and_not_four() {
    let d = tempfile::tempdir().unwrap();
    let ok = put(d.path(), "ok.tar.gz", &targz(&[("a/b/c/prog", b"1", 0o755), ("a/b/c/side", b"2", 0o644)], &[]));
    let to = d.path().join("ok");
    go(&ok, &to, 0, "prog").unwrap();
    assert!(to.join("side").exists(), "the folder that holds it is the result");
    let far = put(d.path(), "far.tar.gz", &targz(&[("a/b/c/d/prog", b"1", 0o755)], &[]));
    let e = go(&far, &d.path().join("far"), 0, "prog").unwrap_err();
    assert!(e.contains("has no prog in it"), "{e}");
    assert!(!d.path().join("far").exists() && !partial(&d.path().join("far")).exists());
}

#[test]
fn a_path_that_leaves_the_folder_is_refused_in_a_tar() {
    let d = tempfile::tempdir().unwrap();
    for (i, name) in ["../evil", "a/../../evil", "/etc/evil"].iter().enumerate() {
        let ar = put(d.path(), &format!("e{i}.tar.gz"), &evil_tar(name, b"pwned"));
        let to = d.path().join(format!("to{i}"));
        let e = go(&ar, &to, 0, "evil").unwrap_err();
        assert!(e.contains("leaves the folder") || e.contains("absolute"), "{name}: {e}");
        assert!(!d.path().join("evil").exists() && !Path::new("/etc/evil").exists());
        assert!(!to.exists() && !partial(&to).exists());
    }
}

#[test]
fn a_link_that_leads_out_is_refused() {
    let d = tempfile::tempdir().unwrap();
    for (i, (name, target)) in [("l", "/etc/passwd"), ("l", "../../etc/passwd"), ("l", "a/../../b"), ("l", "")].iter().enumerate() {
        let ar = put(d.path(), &format!("l{i}.tar.gz"), &evil_link_tar(name, target));
        let to = d.path().join(format!("to{i}"));
        let e = go(&ar, &to, 0, "l").unwrap_err();
        assert!(e.contains("leads"), "{target}: {e}");
        assert!(!to.exists() && !partial(&to).exists());
    }
}

#[test]
fn a_path_that_leaves_the_folder_is_refused_in_a_zip() {
    let d = tempfile::tempdir().unwrap();
    for (i, name) in ["../evil.txt", "ok/../../evil.txt", "/abs/evil.txt", "..\\evil.txt", "C:/evil.txt"].iter().enumerate() {
        let ar = put(d.path(), &format!("e{i}.zip"), &zipped(&[("fine.txt", b"ok"), (name, b"pwned")]));
        let to = d.path().join(format!("to{i}"));
        let e = go(&ar, &to, 0, "fine.txt").unwrap_err();
        assert!(e.contains("leaves the folder") || e.contains("absolute"), "{name}: {e}");
        assert!(!d.path().join("evil.txt").exists());
        assert!(!to.exists() && !partial(&to).exists());
    }
}

#[test]
fn a_zip_goes_where_the_program_is_found() {
    let d = tempfile::tempdir().unwrap();
    let ar = put(d.path(), "w.zip", &zipped(&[("bin/llama-server", b"MZ"), ("bin/ggml.dll", b"d"), ("docs/readme.txt", b"r")]));
    let to = d.path().join("w");
    go(&ar, &to, 0, "llama-server").unwrap();
    assert_eq!(fs::read(to.join("llama-server")).unwrap(), b"MZ");
    assert_eq!(fs::read(to.join("ggml.dll")).unwrap(), b"d");
    assert!(!to.join("readme.txt").exists());
    // And with the program in the root of the archive, and a strip.
    let ar = put(d.path(), "r.zip", &zipped(&[("x/uv", b"U"), ("x/uvx", b"X")]));
    let to = d.path().join("r");
    go(&ar, &to, 1, "uv").unwrap();
    assert_eq!(fs::read(to.join("uvx")).unwrap(), b"X");
}

#[test]
fn something_that_is_not_an_archive_is_said_so() {
    let d = tempfile::tempdir().unwrap();
    let ar = put(d.path(), "x.tar.gz", b"this is not an archive at all");
    let e = go(&ar, &d.path().join("x"), 0, "p").unwrap_err();
    assert!(e.contains("not a .tar.gz or a .zip"), "{e}");
    // A broken one.
    let mut gz = targz(&[("a/p", &[1u8; 5000], 0o755)], &[]);
    gz.truncate(gz.len() / 2);
    let ar = put(d.path(), "y.tar.gz", &gz);
    let e = go(&ar, &d.path().join("y"), 0, "p").unwrap_err();
    assert!(e.contains("Could not unpack"), "{e}");
    assert!(!d.path().join("y").exists() && !partial(&d.path().join("y")).exists());
}

#[test]
fn the_names_a_program_may_have() {
    use grayling_fetch::unpack::{find_in, program_names, safe_rel};
    assert_eq!(program_names("llama-server", false), ["llama-server"]);
    assert_eq!(program_names("llama-server", true), ["llama-server", "llama-server.exe"]);
    assert_eq!(program_names("uv.exe", true), ["uv.exe"]);
    let d = tempfile::tempdir().unwrap();
    fs::create_dir_all(d.path().join("a")).unwrap();
    fs::write(d.path().join("a/uv.exe"), b"").unwrap();
    assert_eq!(find_in(d.path(), &program_names("uv", true), 3), Some(d.path().join("a")));
    assert_eq!(find_in(d.path(), &program_names("uv", false), 3), None);
    assert_eq!(safe_rel("a/b/c", 1).unwrap(), Some("b/c".into()));
    assert_eq!(safe_rel("a/", 1).unwrap(), None);
    assert_eq!(safe_rel("./a//b", 0).unwrap(), Some("a/b".into()));
    assert!(safe_rel("a/../b", 0).is_err());
}
