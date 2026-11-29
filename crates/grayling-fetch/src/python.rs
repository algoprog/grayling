//! The private Python for learning, made with uv only: no system Python, no pip of its own.
//!
//! `uv venv --managed-python --python 3.12 <data>/venv`, then `uv pip install`; uv's cache and the Python it downloads stay in the data
//! folder (`UV_CACHE_DIR`, `UV_PYTHON_INSTALL_DIR`). The environment is PyTorch's CPU build (its own index on Linux and Windows, PyPI
//! on a Mac) with the tokenizer, NumPy and safetensors; a second one, `venv-gpu`, has the CUDA build for a tag the host chooses
//! (`cu126`…). A port of `buildVenv` and its markers from Hydor's `setup.ts`.
//!
//! The markers: `.packages` says what an environment holds (another text means making it again, unless it is one that is added to:
//! Hydor's); `.building` says a set-up that was stopped half way carries on (what uv fetched is in its cache).

use crate::download::free_bytes;
use crate::pins::{HYDOR_SUGGEST_TORCH_PACKAGES, HYDOR_TRAIN_PACKAGES, LEARN_PACKAGES, PYTHON_VERSION};
use crate::run::{run_command, runs_ok};
use crate::setup::{Cancel, Report, Setup, SetupError, gb};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

/// Free disk learning's environment needs (PyTorch's CPU build is about 1 GB installed) and the graphics card's (about 6 GB with CUDA).
const CPU_DISK_GB: f64 = 2.0;
const GPU_DISK_GB: f64 = 8.0;
const PYTORCH_CPU: &str = "https://download.pytorch.org/whl/cpu";
const TORCH: &str = "torch>=2.4";
const OTHERS: [&str; 3] = ["tokenizers>=0.20", "numpy", "safetensors>=0.4"];
/// What a Python must be able to import to be taken over from an earlier Hydor.
const IMPORTS: &str = "import torch, tokenizers, numpy, safetensors";

/// The PyTorch builds on download.pytorch.org that CUDA is installed for, newest first.
pub const CUDA_TAGS: [&str; 7] = ["cu130", "cu129", "cu128", "cu126", "cu124", "cu121", "cu118"];

fn tag_version(t: &str) -> Option<(u32, u32)> {
    let n: u32 = t.strip_prefix("cu")?.parse().ok()?;
    Some(if n >= 1000 { (n / 100, n % 100) } else { (n / 10, n % 10) })
}

/// A CUDA tag as the PyTorch index names them (`cu126`).
pub fn valid_tag(t: &str) -> bool {
    t.len() <= 8 && tag_version(t).is_some()
}

/// The newest PyTorch build the driver supports (its CUDA version is at least the build's), or None when it is older than all.
pub fn wheel_tag(cuda: (u32, u32)) -> Option<&'static str> {
    CUDA_TAGS.iter().copied().find(|t| tag_version(t).is_some_and(|v| v <= cuda))
}

/// Whether a PyTorch build installed earlier (its tag) still suits a wanted one: it is not newer than the driver allows.
pub fn tag_suits(have: &str, want: &str) -> bool {
    matches!((tag_version(have), tag_version(want)), (Some(h), Some(w)) if h <= w)
}

/// One `uv pip install`: from which index (none: PyPI's), what, and what it is called while it runs.
struct PipStep {
    index: Option<String>,
    packages: Vec<String>,
    label: &'static str,
}

/// What a private Python environment is made of.
struct VenvPlan {
    dir: PathBuf,
    python: PathBuf,
    /// Written into the folder when everything is installed.
    marker: String,
    /// The markers of environments that are added to rather than made again.
    keep: Vec<String>,
    steps: Vec<PipStep>,
    disk_gb: f64,
    /// What an environment that is there but not this one is told when it is taken away.
    removing: &'static str,
}

impl Setup {
    pub fn venv_dir(&self) -> PathBuf {
        self.data_dir().join("venv")
    }

    pub fn gpu_venv_dir(&self) -> PathBuf {
        self.data_dir().join("venv-gpu")
    }

    fn python_in(&self, dir: &Path) -> PathBuf {
        if self.platform().windows() { dir.join("Scripts").join("python.exe") } else { dir.join("bin").join("python") }
    }

    /// The Python that runs learning on the processor: `GRAYLING_PYTHON` (used as it is), else the private one.
    pub fn python_path(&self) -> PathBuf {
        self.overrides().python.clone().unwrap_or_else(|| self.python_in(&self.venv_dir()))
    }

    /// The Python that runs learning on a graphics card: `GRAYLING_PYTHON`, else the private one of `venv-gpu`.
    pub fn gpu_python_path(&self) -> PathBuf {
        self.overrides().python.clone().unwrap_or_else(|| self.python_in(&self.gpu_venv_dir()))
    }

    /// Why learning cannot run on this system, or None: PyTorch has no builds for a Mac with an Intel processor (a Python of one's own
    /// is used as it is).
    pub fn learning_unavailable(&self) -> Option<String> {
        if self.overrides().python.is_some() {
            return None;
        }
        let p = self.platform();
        (p.os == "macos" && p.arch == "x86_64")
            .then(|| "Learning is not possible on a Mac with an Intel processor: PyTorch has no builds for it".to_string())
    }

    fn marker_of(&self, dir: &Path) -> Option<String> {
        fs::read_to_string(dir.join(".packages")).ok().map(|s| s.trim().to_string())
    }

    /// An environment that was moved in and stopped before its marker took its name: the marker made beforehand is the one (this
    /// folder is ours, never the older version's).
    fn promote_marker(&self, dir: &Path) {
        let new = dir.join(".packages.new");
        if new.is_file() {
            let _ = fs::rename(&new, dir.join(".packages"));
        }
    }

    /// The environment for learning on the processor is there (a Python of one's own is used as it is).
    pub fn python_ready(&self) -> bool {
        self.promote_marker(&self.venv_dir());
        if !self.python_path().exists() {
            return false;
        }
        self.overrides().python.is_some() || self.marker_of(&self.venv_dir()).as_deref() == Some(LEARN_PACKAGES)
    }

    /// The graphics card's environment is there with a PyTorch build that suits `tag` (one built for an older CUDA than the driver's
    /// newest does too).
    pub fn gpu_python_ready(&self, tag: &str) -> bool {
        self.promote_marker(&self.gpu_venv_dir());
        if !self.gpu_python_path().exists() {
            return false;
        }
        if self.overrides().python.is_some() {
            return true;
        }
        let have = self.marker_of(&self.gpu_venv_dir());
        have.as_deref().and_then(|h| h.strip_prefix(&format!("{LEARN_PACKAGES} "))).is_some_and(|t| tag_suits(t, tag))
    }

    fn uv_env(&self) -> Vec<(String, String)> {
        let d = self.data_dir();
        vec![
            ("UV_CACHE_DIR".into(), d.join("uv-cache").to_string_lossy().into_owned()),
            ("UV_PYTHON_INSTALL_DIR".into(), d.join("python").to_string_lossy().into_owned()),
            ("UV_NO_CONFIG".into(), "1".into()),
            ("UV_NO_PROGRESS".into(), "1".into()),
        ]
    }

    fn uv_run(&self, uv: &Path, args: Vec<OsString>, label: &str, report: &Report, cancel: &Cancel) -> Result<(), SetupError> {
        report(label);
        // What would send uv elsewhere than the private environment is left out of its environment.
        run_command(
            uv,
            &args,
            &self.uv_env(),
            &["VIRTUAL_ENV", "UV_PYTHON", "UV_PROJECT_ENVIRONMENT", "UV_INDEX_URL", "UV_EXTRA_INDEX_URL", "UV_DEFAULT_INDEX"],
            label,
            cancel,
        )
    }

    /// Makes the environment and installs the libraries into it (the pieces already there are kept); stopped half way it carries on.
    fn build_venv(&self, v: &VenvPlan, ready: &dyn Fn() -> bool, report: &Report, cancel: &Cancel) -> Result<(), SetupError> {
        if ready() {
            return Ok(());
        }
        let data = self.data_dir();
        fs::create_dir_all(data).map_err(|e| SetupError::failed(format!("Could not make the folder {}: {e}", data.display())))?;
        let have = self.marker_of(&v.dir);
        let building = fs::read_to_string(v.dir.join(".building")).ok();
        if v.dir.exists()
            && have.as_deref() != Some(&v.marker)
            && !have.as_ref().is_some_and(|h| v.keep.contains(h))
            && building.as_deref() != Some(&v.marker)
        {
            report(v.removing);
            let _ = fs::remove_dir_all(&v.dir);
        }
        let disk = gb(free_bytes(data));
        if disk < v.disk_gb {
            return Err(SetupError::failed(format!(
                "Not enough disk space: {disk:.1} GB free, the Python libraries need about {} GB.",
                v.disk_gb
            )));
        }
        let uv = self.uv().ok_or_else(|| SetupError::failed("uv is not there"))?;
        if !v.python.exists() {
            let _ = fs::remove_dir_all(&v.dir); // what a stopped `uv venv` left
            let args = ["venv", "--quiet", "--managed-python", "--python", PYTHON_VERSION]
                .iter()
                .map(OsString::from)
                .chain([v.dir.clone().into_os_string()])
                .collect();
            self.uv_run(&uv, args, "Making a private Python environment", report, cancel)?;
        }
        fs::create_dir_all(&v.dir)
            .and_then(|_| fs::write(v.dir.join(".building"), &v.marker))
            .map_err(|e| SetupError::failed(format!("Could not write in {}: {e}", v.dir.display())))?;
        for st in &v.steps {
            let mut args: Vec<OsString> = ["pip", "install", "--quiet", "--python"].iter().map(OsString::from).collect();
            args.push(v.python.clone().into_os_string());
            if let Some(i) = &st.index {
                args.extend(["--index-url".into(), i.into()]);
            }
            args.extend(st.packages.iter().map(OsString::from));
            self.uv_run(&uv, args, st.label, report, cancel)?;
        }
        fs::write(v.dir.join(".packages"), &v.marker)
            .map_err(|e| SetupError::failed(format!("Could not write in {}: {e}", v.dir.display())))?;
        let _ = fs::remove_file(v.dir.join(".building"));
        Ok(())
    }

    fn others_step() -> PipStep {
        PipStep { index: None, packages: OTHERS.iter().map(|s| s.to_string()).collect(), label: "Installing the tokenizer and NumPy" }
    }

    /// The private Python environment for learning on the processor: PyTorch's CPU build, the tokenizer, NumPy and safetensors. uv is
    /// fetched first (an error says so on a Mac with an Intel processor, which PyTorch has no builds for).
    pub fn prepare_python(&self, report: impl Fn(&str) + Send + Sync + 'static, cancel: &Cancel) -> Result<(), SetupError> {
        self.single("venv", report, cancel, |r| {
            if self.python_ready() {
                return Ok(());
            }
            if let Some(own) = &self.overrides().python {
                return Err(SetupError::failed(format!("GRAYLING_PYTHON ({}) does not exist", own.display())));
            }
            if let Some(why) = self.learning_unavailable() {
                return Err(SetupError::Failed(why));
            }
            let say = r.clone();
            self.prepare_uv(move |d| say(d), cancel)?;
            let torch = PipStep {
                index: (self.platform().os != "macos").then(|| PYTORCH_CPU.to_string()),
                packages: vec![TORCH.into()],
                label: "Installing PyTorch (CPU) for learning, about 200 MB",
            };
            let plan = VenvPlan {
                dir: self.venv_dir(),
                python: self.python_path(),
                marker: LEARN_PACKAGES.into(),
                keep: vec![HYDOR_TRAIN_PACKAGES.into(), HYDOR_SUGGEST_TORCH_PACKAGES.into()],
                steps: vec![torch, Self::others_step()],
                disk_gb: CPU_DISK_GB,
                removing: "Removing the environment an older version made",
            };
            self.build_venv(&plan, &|| self.python_ready(), r, cancel)
        })
    }

    /// The second environment, with PyTorch's CUDA build `tag` (such as `cu126`), for learning on an NVIDIA card (the first time
    /// about 2.5 GB). The host chooses the tag from the driver's CUDA version ([`wheel_tag`]).
    pub fn prepare_gpu_python(&self, tag: &str, report: impl Fn(&str) + Send + Sync + 'static, cancel: &Cancel) -> Result<(), SetupError> {
        let tag = tag.to_string();
        self.single("venv-gpu", report, cancel, |r| {
            if self.gpu_python_ready(&tag) {
                return Ok(());
            }
            if let Some(own) = &self.overrides().python {
                return Err(SetupError::failed(format!("GRAYLING_PYTHON ({}) does not exist", own.display())));
            }
            if !valid_tag(&tag) {
                return Err(SetupError::failed(format!("{tag} is not a CUDA build of PyTorch (such as cu126)")));
            }
            if self.platform().os == "macos" {
                return Err(SetupError::failed("PyTorch's CUDA builds are for Linux and Windows"));
            }
            let say = r.clone();
            self.prepare_uv(move |d| say(d), cancel)?;
            let torch = PipStep {
                index: Some(format!("https://download.pytorch.org/whl/{tag}")),
                packages: vec![TORCH.into()],
                label: "Installing PyTorch for the graphics card, about 2.5 GB",
            };
            let plan = VenvPlan {
                dir: self.gpu_venv_dir(),
                python: self.gpu_python_path(),
                marker: format!("{LEARN_PACKAGES} {tag}"),
                keep: vec![],
                steps: vec![torch, Self::others_step()],
                disk_gb: GPU_DISK_GB,
                removing: "Removing the graphics card environment an older version made",
            };
            self.build_venv(&plan, &|| self.gpu_python_ready(&tag), r, cancel)
        })
    }

    /// Takes over the environment an earlier Hydor made for learning on the processor (its `suggest/venv`), when its Python still runs
    /// (`python -c "import torch, tokenizers, numpy, safetensors"`), by renaming the folder into place. False when there is already
    /// an environment, the folder is not one of Hydor's, its Python does not run, or it cannot be renamed (another disk).
    pub fn adopt_venv(&self, dir: &Path) -> Result<bool, SetupError> {
        self.adopt(dir, false)
    }

    /// The same for the graphics card's environment (Hydor's `suggest/venv-gpu`), which keeps the CUDA tag it was made for.
    pub fn adopt_gpu_venv(&self, dir: &Path) -> Result<bool, SetupError> {
        self.adopt(dir, true)
    }

    fn adopt(&self, from: &Path, gpu: bool) -> Result<bool, SetupError> {
        let out = Mutex::new(false);
        let key = if gpu { "venv-gpu" } else { "venv" };
        self.single(
            key,
            |_| {},
            &Cancel::new(),
            |_| {
                *out.lock().unwrap() = self.adopt_now(from, gpu);
                Ok(())
            },
        )?;
        Ok(*out.lock().unwrap())
    }

    fn adopt_now(&self, from: &Path, gpu: bool) -> bool {
        if self.overrides().python.is_some() || self.learning_unavailable().is_some() {
            return false;
        }
        let target = if gpu { self.gpu_venv_dir() } else { self.venv_dir() };
        if from == target || !from.is_dir() || self.python_in(&target).exists() {
            return false;
        }
        let _ = fs::remove_file(from.join(".packages.new")); // what a crash left in the folder it was to be moved from
        let py = self.python_in(from);
        let Some(mark) = self.marker_of(from).filter(|_| py.exists()) else { return false };
        let marker = if gpu {
            match mark.strip_prefix(&format!("{HYDOR_TRAIN_PACKAGES} ")) {
                Some(tag) if valid_tag(tag) => format!("{LEARN_PACKAGES} {tag}"),
                _ => return false,
            }
        } else if mark == HYDOR_TRAIN_PACKAGES || mark == HYDOR_SUGGEST_TORCH_PACKAGES {
            LEARN_PACKAGES.to_string()
        } else {
            return false;
        };
        let check = |p: &Path| runs_ok(p, &["-c", IMPORTS], Duration::from_secs(60));
        if !check(&py) {
            return false;
        }
        let _ = fs::remove_dir_all(&target); // what a stopped set-up left, with no Python in it
        // The marker of this version is made inside the environment first (under a name the older version does not read), so that
        // the rename is the one step that moves it: either side is whole, whenever a crash comes.
        if fs::write(from.join(".packages.new"), &marker).is_err() {
            return false;
        }
        if fs::create_dir_all(target.parent().unwrap_or(self.data_dir())).is_err() || fs::rename(from, &target).is_err() {
            let _ = fs::remove_file(from.join(".packages.new"));
            return false;
        }
        let there = self.python_in(&target);
        if fs::rename(target.join(".packages.new"), target.join(".packages")).is_ok() && check(&there) {
            let _ = fs::remove_file(target.join(".building"));
            return true;
        }
        let _ = fs::remove_file(target.join(".packages"));
        if fs::rename(&target, from).is_ok() {
            let _ = fs::remove_file(from.join(".packages.new"));
        }
        false
    }
}
