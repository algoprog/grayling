//! Grayling's desktop app (docs/desktop.md, docs/desktop-ui.md): a tray app. This crate is the shell: the tray, the windows that show the
//! pages (`apps/desktop/ui`), the commands the pages call, updates, starting at sign-in, and on macOS and Windows the loop of
//! `grayling-app` with the system's own text-box reader (`grayling-macos`, `grayling-windows`). On Linux the input method
//! (`grayling-ibus`) does the loop's work; the app shows its settings, the welcome and the tray.
//!
//! **Trust** (docs/design.md): the app never sees keys; it opens no connection but the engine host's socket on this computer (the look for
//! a newer version is a process of its own, which is given no text: [`updates`]); nothing it writes holds what was typed but the encrypted
//! bag. A crash leaves one technical line in `<data>/app.log`, with no text in it ([`crashlog`]).

pub mod args;
pub mod autostart;
pub mod bagview;
pub mod commands;
pub mod core;
pub mod crashlog;
pub mod engine;
pub mod host;
pub mod input;
pub mod panes;
pub mod predictions;
pub mod problems;
pub mod programs;
pub mod tray;
pub mod updates;
pub mod urls;
pub mod words;

use crate::core::{Core, VERSION};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tauri::{AppHandle, Manager, RunEvent};

/// Ends the app on the person's word (the tray's Quit, `--quit`): the loop first (hotkeys released), the engine host when nobody else uses
/// it, then the process.
pub fn quit(app: &AppHandle, core: &Arc<Core>) {
    let (app, core) = (app.clone(), core.clone());
    // However long the steps below take (a program that does not answer the loop, a host slow to say it is alone), the person asked
    // for the app to end, and the installer's hooks wait for it: the process ends by [`QUIT_LIMIT`] from now.
    let _ = std::thread::Builder::new().name("grayling-quit-limit".into()).spawn(|| {
        std::thread::sleep(QUIT_LIMIT);
        crashlog::line("quit", "quitting took longer than its limit: the process is ended");
        std::process::exit(0);
    });
    std::thread::spawn(move || {
        core.quit();
        end(&app);
    });
}

/// How long quitting may take, all of it, before the process is ended without the rest.
const QUIT_LIMIT: Duration = Duration::from_secs(8);

/// How long the event loop has to get to an exit that was asked for before the process is ended without it.
const EXIT_LIMIT: Duration = Duration::from_secs(3);

/// Ends the process, once all that had to be done is done (the loop stopped, the engine host left or told to end). While a menu of the app is
/// open (the tray's) Windows runs a loop of its own, and an exit asked for meanwhile waits for the menu to close: so it is closed first. An
/// event loop that does not get to the exit all the same is not waited for longer than [`EXIT_LIMIT`]: `--quit` (the installer's hooks run
/// it before they replace the program) must end the app.
pub(crate) fn end(app: &AppHandle) {
    #[cfg(windows)]
    let _ = app.run_on_main_thread(|| {
        // SAFETY: ends the menu this thread has open, if it has one.
        let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::EndMenu() };
    });
    app.exit(0);
    let _ = std::thread::Builder::new().name("grayling-end".into()).spawn(|| {
        std::thread::sleep(EXIT_LIMIT);
        crashlog::line("quit", "the event loop did not end: the process is ended");
        std::process::exit(0);
    });
}

/// A program of the Windows subsystem has no console: `--version` prints to the one of the program that started it (when its output is not
/// redirected already).
#[cfg(windows)]
fn attach_console() {
    use windows::Win32::Foundation::GENERIC_WRITE;
    use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_WRITE, OPEN_EXISTING};
    use windows::Win32::System::Console::{
        ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle,
    };
    use windows::core::w;
    // SAFETY: plain calls; a handle that cannot be made leaves the output where it was.
    unsafe {
        if GetStdHandle(STD_OUTPUT_HANDLE).is_ok_and(|h| !h.is_invalid() && !h.0.is_null()) {
            return;
        }
        if AttachConsole(ATTACH_PARENT_PROCESS).is_err() {
            return;
        }
        if let Ok(h) = CreateFileW(w!("CONOUT$"), GENERIC_WRITE.0, FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, None) {
            let _ = SetStdHandle(STD_OUTPUT_HANDLE, h);
            let _ = SetStdHandle(STD_ERROR_HANDLE, h);
        }
    }
}

#[cfg(not(windows))]
fn attach_console() {}

/// What the supervisor does once a second: the loop is looked after, the settings file is looked at (another program may have written it:
/// the input method, the command line), the permission and the input source are looked at, and the tray follows the clock.
fn supervise(core: Arc<Core>) {
    let _ = std::thread::Builder::new().name("grayling-supervisor".into()).spawn(move || {
        let mut tick: u64 = 0;
        let mut was_paused = core.is_paused();
        let mut granted = core.permission().granted;
        let mut screen_reader = core.screen_reader_running();
        while !core.quitting.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_secs(1));
            tick += 1;
            let mut changed = false;
            core.engine.tick(&core);
            if core.settings.lock().unwrap_or_else(|e| e.into_inner()).poll() {
                core.engine.settings_changed(&core);
                changed = true;
            }
            let p = core.is_paused();
            if p != was_paused {
                was_paused = p;
                changed = true;
            }
            let g = core.permission().granted;
            if g != granted {
                granted = g;
                changed = true;
            }
            // A screen reader that came or went (the loop asks the system itself; on Linux input.rs asks `grayling-ibus`).
            let r = core.screen_reader_running();
            if r != screen_reader {
                screen_reader = r;
                changed = true;
            }
            let windows_open = core.app().is_some_and(panes::any_open);
            if cfg!(target_os = "linux") && (tick % if windows_open { 3 } else { 30 } == 1) && input::refresh(&core) {
                changed = true;
            }
            // The tray's menu follows the taskbar's theme (Windows) and the minutes left of a pause.
            if (cfg!(windows) && tick.is_multiple_of(3)) || (p && tick.is_multiple_of(30)) {
                changed = true;
            }
            if changed {
                core.notify();
            }
        }
    });
}

/// Asks the `grayling` program for its version, so that the host is replaced when the program is newer than the one that runs.
fn read_program_version(core: Arc<Core>) {
    let Some(program) = core.program.clone() else { return };
    let _ = std::thread::Builder::new().name("grayling-version".into()).spawn(move || {
        if let Some((true, out)) = input::run(&program, &["version"], Duration::from_secs(10))
            && let Some(v) = out.split_whitespace().nth(1).filter(|v| v.chars().next().is_some_and(|c| c.is_ascii_digit()))
        {
            *core.program_version.lock().unwrap_or_else(|e| e.into_inner()) = v.to_string();
            core.notify();
        }
    });
}

/// What the build put in: the pages, the icons, the configuration. (Here once: the macro may be used once in a program.)
fn context() -> tauri::Context<tauri::Wry> {
    tauri::generate_context!()
}

fn updater_key_in(config: &tauri::Config) -> bool {
    config.plugins.0.get("updater").and_then(|u| u.get("pubkey")).and_then(|k| k.as_str()).is_some_and(|k| !k.trim().is_empty())
}

/// Windows: `--quit`. The word is carried to the first copy by the single-instance plugin, whose second copy ends as soon as it has said it; so the copies of this
/// program that run are noted first, a helper (this program again, marked) says the word, and this one waits for them to be gone. 0 when they are (or none ran),
/// 1 when one still runs after 5 s.
#[cfg(windows)]
fn quit_and_wait() -> i32 {
    use grayling_protocol::winproc;
    let Ok(me) = std::env::current_exe() else { return 1 };
    let first = winproc::others_with_image(&me);
    if first.is_empty() {
        return 0;
    }
    let Ok(mut sender) = std::process::Command::new(&me).arg("--quit").env("GRAYLING_QUIT_SENDER", "1").spawn() else { return 1 };
    let gone = winproc::wait_gone(&first, Duration::from_secs(5));
    let _ = sender.kill();
    let _ = sender.wait();
    if gone { 0 } else { 1 }
}

pub fn run() {
    let args = args::parse(std::env::args().skip(1));
    if args.version || args.help {
        attach_console();
        if args.version {
            println!("grayling-desktop {VERSION} (pages: {})", env!("GRAYLING_PAGES"));
        } else {
            print!("{}", args::HELP);
        }
        return;
    }
    if let Some(job) = args.updates {
        updates::run_process(job, context());
        return;
    }
    // `--quit` asks the copy that runs to end, and comes back only when it has (up to 5 s): the installer's hooks start it and go on to replace the file.
    #[cfg(windows)]
    if args.quit && std::env::var_os("GRAYLING_QUIT_SENDER").is_none() {
        std::process::exit(quit_and_wait());
    }
    let data = match grayling_protocol::paths::Paths::resolve() {
        Ok(p) => p.data,
        Err(e) => {
            eprintln!("grayling-desktop: no data folder: {e}");
            std::process::exit(1);
        }
    };
    let _ = grayling_app::settings::create_private_dir(&data);
    crashlog::install(&data, VERSION);

    let channel = updates::detect();
    let core = Core::new(data, engine::find_program(), channel);
    let context = context();
    let updater_on = channel == updates::Channel::App && updater_key_in(context.config());
    core.updater_on.store(updater_on, Ordering::SeqCst);

    let c_single = core.clone();
    let mut builder = tauri::Builder::default()
        // First: a second start tells the first (to show Settings, or to end) and ends.
        .plugin(tauri_plugin_single_instance::init(move |app, argv, _cwd| {
            let a = args::parse(argv.into_iter().skip(1));
            if a.quit {
                quit(app, &c_single);
            } else if !a.hidden || a.settings_window().is_some() {
                // (A second start that is only `--hidden`, as a start at sign-in is, has nothing to show.)
                panes::open_settings(app, &c_single, a.settings_window().filter(|p| !p.is_empty()));
            }
        }))
        .plugin(tauri_plugin_opener::init());
    if channel != updates::Channel::Store {
        builder = builder.plugin(autostart::plugin());
    }
    #[cfg(target_os = "macos")]
    {
        builder = builder.on_window_event(|window, event| {
            if let tauri::WindowEvent::Destroyed = event {
                panes::window_destroyed(window.app_handle(), window.label());
            }
        });
    }

    let c_setup = core.clone();
    let app = builder
        .manage(core.clone())
        .invoke_handler(tauri::generate_handler![
            commands::app_state,
            commands::set_settings,
            commands::set_host_settings,
            commands::pause,
            commands::ask_permission,
            commands::open_permission_settings,
            commands::set_up_input_source,
            commands::set_up_models,
            commands::retry,
            commands::open_models_folder,
            commands::bag_list,
            commands::bag_delete,
            commands::learn,
            commands::forget_kept,
            commands::reset_counts,
            commands::set_autostart,
            commands::programs,
            commands::pick_program,
            commands::check_update,
            commands::install_update,
            commands::updated_seen,
            commands::open_url,
            commands::finish_welcome,
            commands::quit,
            commands::try_suggest,
            commands::set_system_predictions,
        ])
        .setup(move |app| {
            let core = c_setup;
            if args.quit {
                // Nothing runs that could be told to end.
                std::process::exit(0);
            }
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            #[cfg(target_os = "macos")]
            {
                // The fonts the app carries (Lato, Inter), for this process only: the grey text is drawn in the font of a program that
                // names one of them, or is known to draw with it (Slack's Lato).
                if let Ok(dir) = app.path().resource_dir() {
                    grayling_macos::register_fonts(&dir.join("fonts"));
                }
            }
            let handle = app.handle().clone();
            // The fonts the app carries (Lato, Inter) are where the grey text finds a web font's own font: in the resources, next to the program.
            #[cfg(windows)]
            if let Ok(dir) = handle.path().resource_dir() {
                grayling_windows::use_fonts(&dir.join("fonts"));
            }
            core.attach(handle.clone());
            let welcomed = core.settings_value().welcomed;
            // First start: start at sign-in is on. (Later it is the person's choice, kept in the settings and in the system.)
            let mut on = autostart::is_on(&handle, core.channel);
            if !welcomed && core.settings_value().autostart && !on {
                match autostart::set(&handle, core.channel, true) {
                    Ok(()) => on = true,
                    Err(_) => core.report(problems::Fact::Autostart),
                }
            }
            core.autostart.store(on, Ordering::SeqCst);
            tray::build(&handle, &core)?;
            let c = core.clone();
            core.host.on_change(move || c.notify());
            core.host.start();
            core.start_notifier();
            supervise(core.clone());
            read_program_version(core.clone());
            programs::track_front(core.clone());
            updates::load_updated(&core);
            if core.updater_on.load(Ordering::SeqCst) {
                updates::clean_cache();
                updates::start_checking(handle.clone(), core.clone());
            }
            updates::test_hook(&handle, &core);
            if cfg!(windows) {
                updates::clean_leftovers();
            }
            // At sign-in (`--hidden`, or the Store's startup task) the tray is enough. A start by hand opens a window: the welcome the first
            // time, Settings after.
            let hidden = args.hidden || (core.channel == updates::Channel::Store && updates::started_by_startup_task());
            updates::note("start", if args.settings_window().is_none() && hidden { "hidden" } else { "window" });
            if let Some(page) = args.settings_window() {
                panes::open_settings(&handle, &core, Some(page));
            } else if !hidden {
                if welcomed { panes::open_settings(&handle, &core, None) } else { panes::open_welcome(&handle) }
            }
            core.notify();
            Ok(())
        })
        .build(context)
        .unwrap_or_else(|e| {
            crashlog::line("start", "the app could not be built");
            eprintln!("grayling-desktop: cannot start: {e}");
            std::process::exit(1);
        });

    let core_end = core.clone();
    app.run(move |app, event| match event {
        // The last window closed: the app stays in the tray.
        RunEvent::ExitRequested { api, code, .. } if code.is_none() => api.prevent_exit(),
        RunEvent::Exit => core_end.shutdown(),
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => panes::open_settings(app, &core_end, None),
        _ => {
            let _ = app.state::<Arc<Core>>();
        }
    });
}

#[cfg(test)]
mod tests {
    /// The build script lists the commands for the permissions of the capabilities file: they must be those the handler has.
    #[test]
    fn the_build_script_knows_the_commands() {
        let build = include_str!("../build.rs");
        for n in crate::commands::NAMES {
            assert!(build.contains(&format!("\"{n}\"")), "{n} is not in build.rs");
        }
        let caps = include_str!("../capabilities/default.json");
        for n in crate::commands::NAMES {
            assert!(caps.contains(&format!("\"allow-{}\"", n.replace('_', "-"))), "{n} is not in capabilities/default.json");
        }
        let lib = include_str!("lib.rs");
        for n in crate::commands::NAMES {
            assert!(lib.contains(&format!("commands::{n},")), "{n} is not in the handler");
        }
    }
}
