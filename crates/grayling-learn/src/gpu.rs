//! Where a run of learning is done: on the processor, or on the graphics card when there is one to use (an NVIDIA card with
//! room and not busy, one no other program uses first, else one a model server waits on idle; or a Mac's own). The choice is
//! made at the start of every run, from what the computer says then, and everything it needs from outside (the system, the
//! environment, nvidia-smi's answers) can be handed in, so the rules are checked without a card. A port of Hydor's
//! server/suggest/gpu.ts.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use grayling_protocol::messages::Device;

use crate::util::which;

/// A card needs this much memory free (MiB) and must be less busy than this (percent) to be learned on.
pub const GPU_NEED_MB: u64 = 4096;
pub const GPU_BUSY_MAX: f64 = 50.0;
/// With this much free (MiB) a run does the whole batch in one piece (about 5 GB at its peak on an RTX 4090); a card with less
/// does it in pieces of 1,024 tokens (the same gradient, under 4 GB at its peak, a little slower).
pub const GPU_ROOMY_MB: u64 = 6144;
/// A program that holds this much memory (MiB) on a card is taken for a model server (vLLM, Ollama, llama.cpp…); a desktop's
/// own use of a card is far below it. A card with no such program is chosen first.
pub const GPU_OTHERS_MAX_MB: u64 = 1024;
/// When every card with room has a model server on it, learning shares one whose server is idle: under this busy (percent) in
/// each of `GPU_SHARED_LOOKS` looks a second apart, as one look can fall between two of its requests.
pub const GPU_SHARED_BUSY_MAX: f64 = 20.0;
pub const GPU_SHARED_LOOKS: usize = 3;
/// On a card it shares, a run leaves this much memory (MiB) free beyond what it takes, for the programs already there.
pub const GPU_SPARE_MB: u64 = 2048;

#[derive(Debug, Clone, PartialEq)]
pub struct GpuInfo {
    pub index: u32,
    pub name: String,
    pub free_mb: u64,
    /// How busy it is (percent).
    pub util: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Cpu,
    Cuda,
    Mps,
}

impl Kind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Kind::Cpu => "cpu",
            Kind::Cuda => "cuda",
            Kind::Mps => "mps",
        }
    }
    pub fn parse(s: &str) -> Option<Kind> {
        match s {
            "cpu" => Some(Kind::Cpu),
            "cuda" => Some(Kind::Cuda),
            "mps" => Some(Kind::Mps),
            _ => None,
        }
    }
}

/// The answer: where to learn, and when it is the processor although the graphics card was wanted, why not.
#[derive(Debug, Clone, PartialEq)]
pub struct Pick {
    pub kind: Kind,
    pub name: Option<String>,
    /// cuda: the card's number (`CUDA_VISIBLE_DEVICES` for the run).
    pub index: Option<u32>,
    /// cuda: the memory the run may take on it (MiB): what was free when it was chosen, less `GPU_SPARE_MB` on a card it shares.
    pub free_mb: Option<u64>,
    pub why: Option<String>,
    /// cuda: the PyTorch build to use, such as `cu126` (the newest the driver supports).
    pub tag: Option<String>,
}

impl Pick {
    pub fn cpu() -> Pick {
        Pick { kind: Kind::Cpu, name: None, index: None, free_mb: None, why: None, tag: None }
    }
    pub fn cpu_because(why: impl Into<String>) -> Pick {
        Pick { why: Some(why.into()), ..Pick::cpu() }
    }
    pub fn device(&self) -> Device {
        Device { kind: self.kind.as_str().into(), name: self.name.clone() }
    }
}

/// The lines of `nvidia-smi --query-gpu=index,name,memory.free,utilization.gpu --format=csv,noheader,nounits`.
pub fn parse_gpus(csv: &str) -> Vec<GpuInfo> {
    let mut out = Vec::new();
    for line in csv.lines() {
        let f: Vec<&str> = line.split(',').map(str::trim).collect();
        if f.len() < 4 {
            continue;
        }
        let Ok(index) = f[0].parse::<u32>() else { continue };
        // A card that reports "[N/A]" for its memory or use is one nothing can be said of: left out.
        let (Some(free), Some(util)) = (num(f[f.len() - 2]), num(f[f.len() - 1])) else { continue };
        out.push(GpuInfo { index, name: f[1..f.len() - 2].join(", "), free_mb: free.max(0.0) as u64, util });
    }
    out
}

fn num(s: &str) -> Option<f64> {
    s.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// The CUDA version the driver supports, from the header of plain `nvidia-smi` ("CUDA Version: 12.4").
pub fn parse_cuda(text: &str) -> Option<(u32, u32)> {
    let lower = text.to_ascii_lowercase();
    let at = lower.find("cuda version:")? + "cuda version:".len();
    let rest = text[at..].trim_start();
    let (major, rest) = split_digits(rest)?;
    let rest = rest.strip_prefix('.')?;
    let (minor, _) = split_digits(rest)?;
    Some((major, minor))
}

fn split_digits(s: &str) -> Option<(u32, &str)> {
    let n = s.bytes().take_while(u8::is_ascii_digit).count();
    if n == 0 {
        return None;
    }
    Some((s[..n].parse().ok()?, &s[n..]))
}

/// The PyTorch builds on download.pytorch.org that CUDA is installed for, newest first.
const TAGS: [&str; 7] = ["cu130", "cu129", "cu128", "cu126", "cu124", "cu121", "cu118"];

fn tag_version(t: &str) -> (u32, u32) {
    let n: u32 = t.get(2..).and_then(|s| s.parse().ok()).unwrap_or(0);
    if n >= 1000 { (n / 100, n % 100) } else { (n / 10, n % 10) }
}

fn at_most(a: (u32, u32), b: (u32, u32)) -> bool {
    a.0 < b.0 || (a.0 == b.0 && a.1 <= b.1)
}

/// The newest PyTorch build the driver supports (its CUDA version is at least the build's), or None when it is older than all.
pub fn wheel_tag(cuda: (u32, u32)) -> Option<&'static str> {
    TAGS.iter().copied().find(|t| at_most(tag_version(t), cuda))
}

/// Whether a PyTorch build installed earlier (its tag) still suits a wanted one: it is not newer than the driver allows.
pub fn tag_suits(have: &str, want: &str) -> bool {
    let ok = have.len() > 2 && have.starts_with("cu") && have[2..].bytes().all(|b| b.is_ascii_digit());
    ok && at_most(tag_version(have), tag_version(want))
}

/// The cards the environment's `CUDA_VISIBLE_DEVICES` leaves to use: None when it is not set (all of them), else their numbers
/// (an empty list: none). CUDA stops reading the list at the first entry that is not a number (a card's UUID cannot be matched
/// with nvidia-smi's numbers: it leaves none).
pub fn visible_cards(env: Option<&str>) -> Option<Vec<u32>> {
    let env = env?;
    let mut out = Vec::new();
    for part in env.split(',') {
        let t = part.trim();
        match t.parse::<u32>() {
            Ok(n) if t.bytes().all(|b| b.is_ascii_digit()) => out.push(n),
            _ => break,
        }
    }
    Some(out)
}

/// The memory the largest program on each card holds (MiB), by the card's number: from `--query-gpu=index,uuid` and
/// `--query-compute-apps=gpu_uuid,used_memory`. Lines that are not of that shape are passed over.
pub fn others_by_card(uuids: &str, apps: &str) -> BTreeMap<u32, u64> {
    let mut by_uuid = BTreeMap::new();
    for line in uuids.lines() {
        let mut f = line.split(',').map(str::trim);
        let (Some(i), Some(u)) = (f.next(), f.next()) else { continue };
        if !i.is_empty()
            && i.bytes().all(|b| b.is_ascii_digit())
            && u.len() >= 4
            && u[..4].eq_ignore_ascii_case("GPU-")
            && let Ok(i) = i.parse::<u32>()
        {
            by_uuid.insert(u.to_string(), i);
        }
    }
    let mut out: BTreeMap<u32, u64> = BTreeMap::new();
    for line in apps.lines() {
        let mut f = line.split(',').map(str::trim);
        let (Some(u), Some(mb)) = (f.next(), f.next()) else { continue };
        let (Some(i), Some(m)) = (by_uuid.get(u), num(mb)) else { continue };
        let e = out.entry(*i).or_insert(0);
        *e = (*e).max(m.max(0.0) as u64);
    }
    out
}

/// The card to learn on, or why none. Among the cards with room and less than half busy: the one with the most memory free that
/// no other program holds `GPU_OTHERS_MAX_MB` or more on; when a model server is on each of them, the one with the most free whose
/// server is idle and that has `GPU_SPARE_MB` more than the run needs, which the run leaves to it (`shared`, with `free_mb` the
/// memory the run may take).
pub fn best_gpu(gpus: &[GpuInfo], visible: Option<&[u32]>, others: &BTreeMap<u32, u64>) -> Result<(GpuInfo, bool), String> {
    if gpus.is_empty() {
        return Err("No NVIDIA graphics card was found".into());
    }
    let mine: Vec<&GpuInfo> = gpus.iter().filter(|g| visible.is_none_or(|v| v.contains(&g.index))).collect();
    if mine.is_empty() {
        return Err("CUDA_VISIBLE_DEVICES or GRAYLING_GPUS leaves no graphics card for this app".into());
    }
    let roomy: Vec<&GpuInfo> = mine.iter().copied().filter(|g| g.free_mb >= GPU_NEED_MB && g.util < GPU_BUSY_MAX).collect();
    if roomy.is_empty() {
        let top = mine.iter().copied().fold(mine[0], |a, b| if b.free_mb > a.free_mb { b } else { a });
        return Err(format!(
            "No graphics card has {} GB free and is less than half busy ({} has {:.1} GB free and is {}% busy)",
            GPU_NEED_MB / 1024,
            top.name,
            top.free_mb as f64 / 1024.0,
            fmt_util(top.util)
        ));
    }
    let most = |l: &[&GpuInfo]| -> GpuInfo { l.iter().copied().fold(l[0], |a, b| if b.free_mb > a.free_mb { b } else { a }).clone() };
    let own: Vec<&GpuInfo> = roomy.iter().copied().filter(|g| others.get(&g.index).copied().unwrap_or(0) < GPU_OTHERS_MAX_MB).collect();
    if !own.is_empty() {
        return Ok((most(&own), false));
    }
    let idle: Vec<&GpuInfo> =
        roomy.iter().copied().filter(|g| g.util < GPU_SHARED_BUSY_MAX && g.free_mb >= GPU_NEED_MB + GPU_SPARE_MB).collect();
    if !idle.is_empty() {
        let mut g = most(&idle);
        g.free_mb -= GPU_SPARE_MB;
        return Ok((g, true));
    }
    let g = most(&roomy);
    Err(format!(
        "Every graphics card with room has a model server on it that is busy or leaves too little memory beside it ({} {} is {}% busy with {:.1} GB free; sharing a card takes under {}% busy and {} GB free)",
        g.name,
        g.index,
        fmt_util(g.util),
        g.free_mb as f64 / 1024.0,
        fmt_util(GPU_SHARED_BUSY_MAX),
        (GPU_NEED_MB + GPU_SPARE_MB) / 1024
    ))
}

fn fmt_util(u: f64) -> String {
    if u.fract() == 0.0 { format!("{}", u as i64) } else { format!("{u}") }
}

/// Each card as the worst of several looks at it: the least memory free and the most busy seen.
pub fn worst_of(looks: &[Vec<GpuInfo>]) -> Vec<GpuInfo> {
    let Some(first) = looks.first() else { return Vec::new() };
    first
        .iter()
        .map(|g| {
            let seen: Vec<&GpuInfo> = looks.iter().flat_map(|l| l.iter().filter(|h| h.index == g.index)).collect();
            GpuInfo {
                free_mb: seen.iter().map(|h| h.free_mb).min().unwrap_or(g.free_mb),
                util: seen.iter().map(|h| h.util).fold(f64::MIN, f64::max),
                ..g.clone()
            }
        })
        .collect()
}

fn both(a: Option<Vec<u32>>, b: Option<Vec<u32>>) -> Option<Vec<u32>> {
    match (a, b) {
        (None, b) => b,
        (a, None) => a,
        (Some(a), Some(b)) => Some(a.into_iter().filter(|i| b.contains(i)).collect()),
    }
}

/// What the choice reads of the environment (by name: `CUDA_VISIBLE_DEVICES`, `GRAYLING_GPUS`, `GRAYLING_NVIDIA_SMI`).
#[derive(Debug, Clone, Default)]
pub struct GpuEnv {
    pub cuda_visible_devices: Option<String>,
    pub gpus: Option<String>,
    pub nvidia_smi: Option<PathBuf>,
}

impl GpuEnv {
    pub fn from_process() -> GpuEnv {
        let get = |k: &str| std::env::var(k).ok();
        GpuEnv {
            cuda_visible_devices: get("CUDA_VISIBLE_DEVICES"),
            gpus: get("GRAYLING_GPUS"),
            nvidia_smi: std::env::var_os("GRAYLING_NVIDIA_SMI").filter(|v| !v.is_empty()).map(PathBuf::from),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Linux,
    Windows,
    Mac,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arch {
    X64,
    Arm64,
    Other,
}

impl Platform {
    pub fn current() -> Platform {
        if cfg!(target_os = "linux") {
            Platform::Linux
        } else if cfg!(windows) {
            Platform::Windows
        } else if cfg!(target_os = "macos") {
            Platform::Mac
        } else {
            Platform::Other
        }
    }
}

impl Arch {
    pub fn current() -> Arch {
        if cfg!(target_arch = "x86_64") {
            Arch::X64
        } else if cfg!(target_arch = "aarch64") {
            Arch::Arm64
        } else {
            Arch::Other
        }
    }
}

/// nvidia-smi's answer for these arguments, or None when it is not there or fails.
pub type Smi = dyn Fn(&[&str]) -> Option<String> + Send + Sync;

/// Runs nvidia-smi (or the program `exe` names, for a test) with arguments: 15 s at most, a short environment of its own (it
/// ignores `CUDA_VISIBLE_DEVICES`, and nothing else goes to it).
pub fn nvidia_smi(args: &[&str], exe: Option<&PathBuf>) -> Option<String> {
    let exe = match exe {
        Some(e) => e.clone(),
        None => {
            let fallbacks: &[&str] = if cfg!(windows) {
                &["C:\\Windows\\System32\\nvidia-smi.exe", "C:\\Program Files\\NVIDIA Corporation\\NVSMI\\nvidia-smi.exe"]
            } else {
                &[]
            };
            which("nvidia-smi", fallbacks)?
        }
    };
    let mut cmd = Command::new(exe);
    cmd.args(args).env_clear().stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    for k in ["PATH", "SYSTEMROOT", "HOME"] {
        if let Some(v) = std::env::var_os(k) {
            cmd.env(k, v);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.by_ref().take(1 << 20).read_to_end(&mut buf);
        buf
    });
    let end = Instant::now() + Duration::from_secs(15);
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(5)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    let out = reader.join().ok()?;
    status.success().then(|| String::from_utf8_lossy(&out).into_owned())
}

pub struct ChooseOptions {
    /// The setting "Learn on the graphics card".
    pub enabled: bool,
    pub platform: Platform,
    pub arch: Arch,
    pub env: GpuEnv,
    /// nvidia-smi's output for the arguments (by default it runs).
    pub smi: Option<std::sync::Arc<Smi>>,
    /// The time between two looks at a card it would share with a model server (a second by default).
    pub look_gap: Duration,
}

impl ChooseOptions {
    /// This computer, this environment.
    pub fn here(enabled: bool) -> ChooseOptions {
        ChooseOptions {
            enabled,
            platform: Platform::current(),
            arch: Arch::current(),
            env: GpuEnv::from_process(),
            smi: None,
            look_gap: Duration::from_secs(1),
        }
    }
}

const QUERY: [&str; 2] = ["--query-gpu=index,name,memory.free,utilization.gpu", "--format=csv,noheader,nounits"];

/// Where this run learns.
pub fn choose_device(o: &ChooseOptions) -> Pick {
    if !o.enabled {
        return Pick::cpu();
    }
    match o.platform {
        Platform::Mac => {
            return if o.arch == Arch::Arm64 {
                Pick { kind: Kind::Mps, name: Some("Apple silicon".into()), ..Pick::cpu() }
            } else {
                Pick::cpu_because("Only a Mac with Apple silicon learns on its graphics")
            };
        }
        Platform::Other => return Pick::cpu_because("No graphics card support on this system"),
        Platform::Windows if o.arch != Arch::X64 => return Pick::cpu_because("PyTorch has no graphics card build for this computer"),
        _ => {}
    }
    let exe = o.env.nvidia_smi.clone();
    let smi = |args: &[&str]| -> Option<String> {
        match &o.smi {
            Some(f) => f(args),
            None => nvidia_smi(args, exe.as_ref()),
        }
    };
    let Some(list) = smi(&QUERY) else { return Pick::cpu_because("No NVIDIA graphics card was found") };
    let gpus = parse_gpus(&list);
    // What other programs hold on each card (a card a model server is on is shared only while it is idle); an answer that cannot
    // be read counts no programs.
    let others = if gpus.is_empty() {
        BTreeMap::new()
    } else {
        let uuids = smi(&["--query-gpu=index,uuid", "--format=csv,noheader,nounits"]).unwrap_or_default();
        let apps = smi(&["--query-compute-apps=gpu_uuid,used_memory", "--format=csv,noheader,nounits"]).unwrap_or_default();
        others_by_card(&uuids, &apps)
    };
    // The environment's CUDA_VISIBLE_DEVICES, and GRAYLING_GPUS: the cards learning may use (both by number).
    let visible = both(visible_cards(o.env.cuda_visible_devices.as_deref()), visible_cards(o.env.gpus.as_deref()));
    let mut best = best_gpu(&gpus, visible.as_deref(), &others);
    // A card to share is looked at again, a second apart, and chosen only if it stays idle with room in every look (it may then
    // be another card that did). A look that cannot be read is passed over.
    if matches!(best, Ok((_, true))) {
        let mut looks = vec![gpus.clone()];
        for _ in 1..GPU_SHARED_LOOKS {
            std::thread::sleep(o.look_gap);
            if let Some(again) = smi(&QUERY) {
                looks.push(parse_gpus(&again));
            }
        }
        best = best_gpu(&worst_of(&looks), visible.as_deref(), &others);
    }
    let gpu = match best {
        Ok((g, _)) => g,
        Err(why) => return Pick::cpu_because(why),
    };
    let Some(cuda) = parse_cuda(&smi(&[]).unwrap_or_default()) else {
        return Pick::cpu_because("The graphics card driver did not say which CUDA version it supports");
    };
    let Some(tag) = wheel_tag(cuda) else {
        return Pick::cpu_because(format!(
            "The graphics card driver is too old for PyTorch (it supports CUDA {}.{}, PyTorch needs 11.8 or newer)",
            cuda.0, cuda.1
        ));
    };
    Pick {
        kind: Kind::Cuda,
        name: Some(gpu.name),
        index: Some(gpu.index),
        free_mb: Some(gpu.free_mb),
        why: None,
        tag: Some(tag.to_string()),
    }
}
