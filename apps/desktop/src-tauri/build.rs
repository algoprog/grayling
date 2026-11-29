//! The build script: Tauri's, and the list of commands the pages may call (each is a permission of the capabilities file; a command that is
//! not on the list cannot be called at all). Keep it in step with `src/commands.rs` (a test checks).

use std::path::Path;

const COMMANDS: &[&str] = &[
    "app_state",
    "set_settings",
    "set_host_settings",
    "pause",
    "ask_permission",
    "open_permission_settings",
    "set_up_input_source",
    "set_up_models",
    "bag_list",
    "bag_delete",
    "learn",
    "forget_kept",
    "reset_counts",
    "set_autostart",
    "programs",
    "pick_program",
    "check_update",
    "install_update",
    "open_url",
    "finish_welcome",
    "quit",
    "try_suggest",
];

fn main() {
    // The pages are built by `npm run build` in apps/desktop/ui. A debug build (cargo check, cargo test, `cargo run`) that is made before
    // they are gets a placeholder page, so that it compiles; a release build never does: it fails, so that no package carries it.
    let dist = Path::new("../ui/dist");
    if !dist.join("index.html").exists() {
        if std::env::var("PROFILE").is_ok_and(|p| p == "release") {
            panic!("apps/desktop/ui/dist/index.html is missing: run `npm ci && npm run build` in apps/desktop/ui first");
        }
        let _ = std::fs::create_dir_all(dist);
        let _ = std::fs::write(dist.join("index.html"), include_str!("placeholder/index.html"));
        let _ = std::fs::write(dist.join("check.js"), include_str!("placeholder/check.js"));
    }
    // The `grayling` program is a sidecar on macOS and Windows (`externalBin`): Tauri looks for `binaries/grayling-<target>[.exe]` when it
    // builds. A debug build without it gets an empty stand-in (never a release build: see `scripts/stage-program.mjs`).
    let target = std::env::var("TARGET").unwrap_or_default();
    if target.contains("apple-darwin") || target.contains("windows") {
        let exe = if target.contains("windows") { ".exe" } else { "" };
        let side = Path::new("binaries").join(format!("grayling-{target}{exe}"));
        if !side.exists() {
            if std::env::var("PROFILE").is_ok_and(|p| p == "release") {
                panic!("{} is missing: run `node apps/desktop/scripts/stage-program.mjs` first", side.display());
            }
            let _ = std::fs::create_dir_all("binaries");
            let _ = std::fs::write(&side, b"");
        }
    }
    println!("cargo:rerun-if-changed=../ui/dist/index.html");
    println!("cargo:rerun-if-changed=capabilities");
    println!("cargo:rerun-if-changed=tauri.conf.json");
    let attributes = tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(COMMANDS));
    tauri_build::try_build(attributes).expect("tauri-build");
}
