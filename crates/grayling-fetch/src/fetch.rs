//! `grayling fetch`: the child process that does the downloading, so that the engine host itself never opens a network connection.
//!
//! It reads a [`Plan`] (one JSON line) from its stdin and writes [`Progress`] lines to its stdout. Its stdin stays open: when that
//! closes (the host stopped it, or died) or the parent process goes away, it stops at once and keeps what it has of a file for later.
//! Exit code: 0 when every file is there, 1 when one could not be had, 2 for a plan it does not understand, 3 when it was stopped.

use crate::download::{self, DISK_MARGIN, Event, FetchError, Options, part_path};
use crate::plan::{Phase, Plan, Progress};
use crate::unpack;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The longest plan line that is read (the plan is small).
const MAX_PLAN: u64 = 8 << 20;
/// Progress is told at most this often (the last bytes of a file always are).
const EVERY: Duration = Duration::from_millis(100);

pub const EXIT_FAILED: u8 = 1;
pub const EXIT_BAD_PLAN: u8 = 2;
pub const EXIT_STOPPED: u8 = 3;

fn mb(n: u64) -> u64 {
    (n as f64 / (1u64 << 20) as f64).round() as u64
}

/// Checks the plan before anything is fetched: addresses, and the free disk space for what is still to come.
pub fn check_plan(plan: &Plan) -> Result<(), String> {
    if plan.files.is_empty() {
        return Err("The plan has no files".into());
    }
    for f in &plan.files {
        download::check_url(&f.url)?;
        if f.dest.is_empty() {
            return Err("A file of the plan has no place to go".into());
        }
        if let Some(u) = &f.unpack
            && (u.to.is_empty() || u.find.is_empty())
        {
            return Err("An archive of the plan does not say where to unpack it or what to look for".into());
        }
    }
    Ok(())
}

/// Free disk space for what is still to be downloaded: the files not there yet (less what a part has), and a margin.
fn check_disk(plan: &Plan) -> Result<(), FetchError> {
    let mut need = 0u64;
    let mut at: Option<PathBuf> = None;
    for f in &plan.files {
        let dest = Path::new(&f.dest);
        if dest.exists() || f.unpack.as_ref().is_some_and(|u| unpack_done(Path::new(&u.to), &u.find)) {
            continue;
        }
        let have = std::fs::metadata(part_path(dest)).map(|m| m.len()).unwrap_or(0);
        need = need.saturating_add(f.bytes.unwrap_or(0).saturating_sub(have));
        at.get_or_insert_with(|| dest.parent().map(Path::to_path_buf).unwrap_or_default());
    }
    let Some(at) = at else { return Ok(()) };
    let free = download::free_bytes(&at);
    if free < need.saturating_add(DISK_MARGIN) {
        return Err(FetchError::Failed(format!(
            "Not enough disk space: {} MB free, about {} MB needed.",
            mb(free),
            mb(need.saturating_add(DISK_MARGIN))
        )));
    }
    Ok(())
}

/// The folder an archive is unpacked to already holds its program.
fn unpack_done(to: &Path, find: &str) -> bool {
    unpack::program_names(find, cfg!(windows)).iter().any(|n| to.join(n).is_file())
}

/// Runs a plan: every file in turn. `emit` hears the progress.
pub fn run_plan(plan: &Plan, cancel: &Arc<AtomicBool>, emit: &mut dyn FnMut(Progress)) -> Result<(), FetchError> {
    check_plan(plan).map_err(FetchError::Failed)?;
    check_disk(plan)?;
    let mut o =
        Options::new(Duration::from_secs(if plan.stall_secs == 0 { crate::plan::STALL_SECS } else { plan.stall_secs }), cancel.clone());
    if let Some(ms) = &plan.retry_ms {
        o = o.with_retry_waits(ms.iter().map(|m| Duration::from_millis(*m)).collect());
    }
    for f in &plan.files {
        let dest = Path::new(&f.dest);
        if let Some(u) = &f.unpack {
            let to = Path::new(&u.to);
            if unpack_done(to, &u.find) {
                emit(Progress::file(&f.dest, f.bytes.unwrap_or(0), f.bytes.unwrap_or(0)));
                continue;
            }
        }
        let mut last = Instant::now() - EVERY;
        let (mut done, mut total) = (0, 0);
        let name = f.dest.clone();
        download::download_file(f, dest, &o, &mut |e| match e {
            Event::Bytes { done: d, total: t } => {
                (done, total) = (d, t);
                if t != 0 && d >= t || last.elapsed() >= EVERY {
                    last = Instant::now();
                    emit(Progress::file(&name, d, t));
                }
            }
            Event::Check { total: t } => emit(Progress::phase(&name, t, t, Phase::Check)),
        })?;
        if done != 0 || total != 0 {
            emit(Progress::file(&f.dest, done.max(total), total.max(done)));
        }
        if let Some(u) = &f.unpack {
            let size = std::fs::metadata(dest).map(|m| m.len()).unwrap_or(0);
            emit(Progress::phase(&f.dest, size, size, Phase::Unpack));
            unpack::unpack(dest, Path::new(&u.to), u.strip as usize, &u.find, cancel)?;
            let _ = std::fs::remove_file(dest);
        }
    }
    Ok(())
}

/// Stops the process's work when its parent is gone (Unix; on Windows the closing of stdin is what says it).
fn watch_parent(cancel: Arc<AtomicBool>, finished: Arc<AtomicBool>) {
    #[cfg(unix)]
    {
        let ppid = std::os::unix::process::parent_id();
        std::thread::spawn(move || {
            while !finished.load(Ordering::Relaxed) {
                if std::os::unix::process::parent_id() != ppid {
                    cancel.store(true, Ordering::Relaxed);
                    return;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        });
    }
    #[cfg(not(unix))]
    {
        let _ = (cancel, finished);
    }
}

fn say(out: &mut impl Write, p: &Progress) -> std::io::Result<()> {
    out.write_all(p.to_line().as_bytes())?;
    out.write_all(b"\n")?;
    out.flush()
}

/// The program `grayling fetch`: reads the plan from `stdin`, tells progress on `stdout`, returns when it is done or stopped.
pub fn run_fetch<R: Read + Send + 'static, W: Write>(stdin: R, mut stdout: W) -> ExitCode {
    let mut input = BufReader::new(stdin);
    let mut line = Vec::new();
    if let Err(e) = (&mut input).take(MAX_PLAN).read_until(b'\n', &mut line) {
        let _ = say(&mut stdout, &Progress::Error { error: format!("The plan could not be read: {e}") });
        return ExitCode::from(EXIT_BAD_PLAN);
    }
    // The plan ended with its line: the stdin that stays open is how the parent says "stop" by closing it. Without the newline it is
    // all there is (`printf '{…}' | grayling fetch`): run it through.
    let watched = line.last() == Some(&b'\n');
    let plan: Plan = match serde_json::from_slice(&line) {
        Ok(p) => p,
        Err(e) => {
            let _ = say(&mut stdout, &Progress::Error { error: format!("The plan is not understood: {e}") });
            return ExitCode::from(EXIT_BAD_PLAN);
        }
    };
    if let Err(e) = check_plan(&plan) {
        let _ = say(&mut stdout, &Progress::Error { error: e });
        return ExitCode::from(EXIT_BAD_PLAN);
    }
    let cancel = Arc::new(AtomicBool::new(false));
    let finished = Arc::new(AtomicBool::new(false));
    if watched {
        let cancel = cancel.clone();
        std::thread::spawn(move || {
            let mut sink = [0u8; 4096];
            loop {
                match input.read(&mut sink) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
            }
            cancel.store(true, Ordering::Relaxed);
        });
    }
    watch_parent(cancel.clone(), finished.clone());
    let mut broken = false;
    let result = run_plan(&plan, &cancel, &mut |p| {
        if !broken && say(&mut stdout, &p).is_err() {
            // Nobody reads: stop.
            broken = true;
            cancel.store(true, Ordering::Relaxed);
        }
    });
    finished.store(true, Ordering::Relaxed);
    match result {
        Ok(()) => {
            let _ = say(&mut stdout, &Progress::Done { done: true });
            ExitCode::SUCCESS
        }
        Err(FetchError::Stopped) => {
            let _ = say(&mut stdout, &Progress::Error { error: "Stopped".into() });
            ExitCode::from(EXIT_STOPPED)
        }
        Err(FetchError::Failed(e)) => {
            let _ = say(&mut stdout, &Progress::Error { error: e });
            ExitCode::from(EXIT_FAILED)
        }
    }
}
