//! What is downloaded, pinned: llama.cpp's prebuilt `llama-server` (one release, each asset's size and SHA-256),
//! Qwen3.5-0.8B-Base as GGUF files (one revision of ggml-org's repository), the small model of Grayling's own (a release on
//! Hugging Face, `algoprog/grayling-49m`, at one revision), and the `uv` program that makes the private Python.
//!
//! A port of Hydor's `server/suggest/pins.ts`; the numbers are the same. [`Pins`] holds them as owned values so that a test can
//! put others in their place; [`Pins::real`] is what the program uses.

use std::collections::BTreeMap;

/// The shape of the engine's `grayling::Calibration` (`crates/grayling/src/api.rs`): plan (`mix`, `llm`, `slm`) → precision → threshold.
pub type Calibration = BTreeMap<String, BTreeMap<String, f64>>;

/// llama.cpp release b12498 (commit 5297534 of 18 November 2026, the one the experiments ran on), the CPU build of each system.
pub const LLAMA_TAG: &str = "b12498";
/// Where a llama.cpp release's files are.
pub const LLAMA_URL_BASE: &str = "https://github.com/ggml-org/llama.cpp/releases/download";

/// One file of a release: how big it is and its SHA-256.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LlamaAsset {
    pub name: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
}

/// By system: `<os>-<arch>` as Node.js names them (`linux-x64`, `darwin-arm64`, `win32-x64`), as Hydor's `pins.ts` does.
pub const LLAMA_ASSETS: &[(&str, LlamaAsset)] = &[
    (
        "linux-x64",
        LlamaAsset {
            name: "llama-b12498-bin-ubuntu-x64.tar.gz",
            bytes: 23_784_147,
            sha256: "f9506ca78e5a25665f726b0ee429cdc3d5cf3e02a10e4068c8af19dd79337ad7",
        },
    ),
    (
        "linux-arm64",
        LlamaAsset {
            name: "llama-b12498-bin-ubuntu-arm64.tar.gz",
            bytes: 19_377_464,
            sha256: "40ea1e7dbe1400774aceacff72a2b2b5845f7a33f403349291b9c9143d906679",
        },
    ),
    (
        "darwin-arm64",
        LlamaAsset {
            name: "llama-b12498-bin-macos-arm64.tar.gz",
            bytes: 17_282_660,
            sha256: "88ba080b2b24bb69012633588c763b7ed20ea60b3f9e7fcbd1a5434eded3e325",
        },
    ),
    (
        "darwin-x64",
        LlamaAsset {
            name: "llama-b12498-bin-macos-x64.tar.gz",
            bytes: 13_054_023,
            sha256: "329a0d46c7bf43c691dc658271c290baac3010751d40e802b501ce548c4de234",
        },
    ),
    (
        "win32-x64",
        LlamaAsset {
            name: "llama-b12498-bin-win-cpu-x64.zip",
            bytes: 25_520_902,
            sha256: "eeb67345805510a1a955430d559336a3c535345d9a19467bf89fa0a6a34d4173",
        },
    ),
    (
        "win32-arm64",
        LlamaAsset {
            name: "llama-b12498-bin-win-cpu-arm64.zip",
            bytes: 13_838_184,
            sha256: "e476e56eb1bf10c35c20853029b0bd506333b6e7aa4c653310acb825ae31c6f3",
        },
    ),
];

/// Qwen3.5-0.8B-Base as GGUF, at a fixed revision of ggml-org's repository (it has no Q4_K_M: the 4-bit file is Q4_0).
pub const GGUF_REPO: &str = "ggml-org/Qwen3.5-0.8B-Base-GGUF";
pub const GGUF_REVISION: &str = "12458f0e52ed1ac94c072952ff8d7dd4f3388fa7";
pub const GGUF_Q8: PinnedFile = PinnedFile {
    from: "Qwen3.5-0.8B-Base-Q8_0.gguf",
    name: "Qwen3.5-0.8B-Base-Q8_0.gguf",
    bytes: 833_591_872,
    sha256: "02fbcf13dd07601e5801cdef73ace47426c422742fa68fd0c607a8b88eea0790",
};
pub const GGUF_Q4: PinnedFile = PinnedFile {
    from: "Qwen3.5-0.8B-Base-Q4_0.gguf",
    name: "Qwen3.5-0.8B-Base-Q4_0.gguf",
    bytes: 563_035_840,
    sha256: "0dabf7f08793293d999ea306cee8c9caa3d76099e791ea2b0ce8f555f4e4098d",
};

/// A file of a Hugging Face repository: its path there, its name in the folder it goes to, its size and SHA-256.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PinnedFile {
    pub from: &'static str,
    pub name: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
}

/// The small model's release (<https://huggingface.co/algoprog/grayling-49m>, called `algoprog/hydor-suggest-49m` until 30 November 2026, an address Hugging Face still
/// leads here; AGPL-3.0-only; its tokenizer Apache-2.0).
pub const SMALL_MODEL_REPO: &str = "algoprog/grayling-49m";
pub const SMALL_MODEL_REVISION: &str = "1ca57a87f69d64a32e80646b87d6857ff013392a";
pub const SMALL_MODEL_FILES: &[PinnedFile] = &[
    PinnedFile {
        from: "LICENSE",
        name: "LICENSE",
        bytes: 34_523,
        sha256: "0d96a4ff68ad6d4b6f1f30f713b18d5184912ba8dd389f86aa7710db079abcb0",
    },
    PinnedFile {
        from: "LICENSE.Apache-2.0",
        name: "LICENSE.Apache-2.0",
        bytes: 11_358,
        sha256: "cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30",
    },
    PinnedFile { from: "NOTICE", name: "NOTICE", bytes: 690, sha256: "97249394e99179d156041d3584a52514dd84446b1ea8d9cee94db1e2abc7ed03" },
    PinnedFile {
        from: "README.md",
        name: "README.md",
        bytes: 6_071,
        sha256: "e6a422ad8bc05fc273629bc8c5ea636be6e61f0071221e718f2bf3fcb1531ec7",
    },
    PinnedFile {
        from: "calibration.json",
        name: "calibration.json",
        bytes: 580,
        sha256: "0b1ad45f156f9c4fbf1dd00db620803263174e146d54248046b1cbe6a5174345",
    },
    PinnedFile {
        from: "config.json",
        name: "config.json",
        bytes: 638,
        sha256: "52d3a69a5b7553138c1cea66fa873eb185c500de19fc1bbb4b081b7a1913934f",
    },
    PinnedFile {
        from: "gate.json",
        name: "gate.json",
        bytes: 920,
        sha256: "e403edd9bc008e7a0ff5f7ffb953abc2d0f68c2438f763f2bec7e38754be6b2f",
    },
    PinnedFile {
        from: "lid.bin",
        name: "lid.bin",
        bytes: 23_160_000,
        sha256: "b0c735486d3699115dd1a9e05e86b09f58da309ade393621a8a20a63f16b1663",
    },
    PinnedFile {
        from: "lid.json",
        name: "lid.json",
        bytes: 4_482,
        sha256: "2d0c7fc81cbe0a2b098e7f05cbb7ba7a17b626a44a45c8e5b8132d85f760c04d",
    },
    PinnedFile {
        from: "model.safetensors",
        name: "model.safetensors",
        bytes: 195_076_072,
        sha256: "5dc54fe574335b4b2fa36f6f49bb35e85033ceca87053b4b45f16f7533d98d93",
    },
    PinnedFile {
        from: "replay/index.json",
        name: "replay/index.json",
        bytes: 2_864_722,
        sha256: "341a125eb80438a50583294c4cae64fac4c045ff596a74776283edc9ca592c71",
    },
    PinnedFile {
        from: "replay/replay.u32",
        name: "replay/replay.u32",
        bytes: 80_000_628,
        sha256: "f21beeda1c0d69f9571f77bf14e4e1817c900a1598e5315831f3736607285007",
    },
    PinnedFile {
        from: "switch.json",
        name: "switch.json",
        bytes: 4_606,
        sha256: "5a4ac98f94da32b18bfb83c65321c7b596cc6550d6a4e157d7d90a16b62e37d3",
    },
    PinnedFile {
        from: "tokenizer.json",
        name: "tokenizer.json",
        bytes: 12_807_196,
        sha256: "fe000e3ed39ed12b8d2481d527d44f93c65d37e87645d2dcc80d1bf9d50d2927",
    },
];
/// The word list (`words.bin`, made by `training/scripts/build_wordlist.py`): the commonest words of each language with how often they
/// are used, which the engine completes the word being typed from. It is a file of the small model's repository on Hugging Face, at the
/// revision that added it (not the model's: nothing else changes, so the model is not downloaded again), and it is a help, not a need:
/// suggestions run without it. Until the revision is filled in ([`words_published`]) it is not downloaded.
pub const WORDS_REVISION: &str = "bc27b489a6380f1fadd22d23d28edf40087ae7e0";
pub const WORDS_FILE: PinnedFile = PinnedFile {
    from: "words.bin",
    name: "words.bin",
    bytes: 23_022_034,
    sha256: "c6d22419bc3323967c8f63259644e3c3c8e5d49b7d4b544b19337318555343b1",
};

/// Whether a revision is a commit's full id (40 hexadecimal digits): the word list's is empty until it is on Hugging Face.
pub fn words_published(revision: &str) -> bool {
    revision.len() == 40 && revision.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The sentence-correction release (<https://huggingface.co/algoprog/grayling-0.8b>): a LoRA adapter for the language model (a GGUF file,
/// loaded into llama-server and applied to correction requests only), `gate.json` (the per-edit thresholds of the settings) and `vocab.bin`
/// (the word list the gate tells a misspelling from a wrong word with). The three are fetched beside the language model, and only where it
/// is used. Until the revision is filled in ([`words_published`] says whether it is a commit's id) nothing is downloaded and
/// the correction is not offered.
pub const CORRECT_REPO: &str = "algoprog/grayling-0.8b";
pub const CORRECT_REVISION: &str = "70500e40ccb3811ce14af388d36fd13791ba9576";
pub const CORRECT_ADAPTER: PinnedFile = PinnedFile {
    from: "grayling-0.8b-v2-adapter-f16.gguf",
    name: "grayling-0.8b-v2-adapter-f16.gguf",
    bytes: 20_468_320,
    sha256: "a78fc24d3c481809cbf0cf4c02b61df61121feda186f72983cc7de90088ed2d3",
};
pub const CORRECT_GATE: PinnedFile = PinnedFile {
    from: "gate.json",
    name: "gate.json",
    bytes: 1_880,
    sha256: "de3795a89a3037a2b7a590f7374e6a4c51edb75641953c8e48def50d3c81c191",
};
pub const CORRECT_VOCAB: PinnedFile = PinnedFile {
    from: "vocab.bin",
    name: "vocab.bin",
    bytes: 4_905_181,
    sha256: "fbd297560a3b27af32ed18a268132f6630ba197ff103fca99388992001deae64",
};
pub const CORRECT_FILES: &[PinnedFile] = &[CORRECT_ADAPTER, CORRECT_GATE, CORRECT_VOCAB];

/// The folders of the cache: `suggest-49m-<the first 12 digits of the revision>` and `qwen3.5-0.8b-base-<…>`. (A release folder holds a
/// `.complete` file with the whole revision once every file is there.)
pub const RELEASE_PREFIX: &str = "suggest-49m-";
pub const GGUF_PREFIX: &str = "qwen3.5-0.8b-base-";
/// The sentence-correction release's folder: `correct-<the first 12 digits of the revision>`.
pub const CORRECT_PREFIX: &str = "correct-";

/// The name of a revision's folder in the cache, with `prefix`.
pub fn folder_name(prefix: &str, revision: &str) -> String {
    format!("{prefix}{}", &revision[..12.min(revision.len())])
}

/// The files a folder must hold to run the small model (a release has more: the card and the licence).
pub const SMALL_MODEL_NEEDS: &[&str] = &[
    "config.json",
    "model.safetensors",
    "tokenizer.json",
    "gate.json",
    "switch.json",
    "calibration.json",
    "lid.json",
    "lid.bin",
    "replay/replay.u32",
    "replay/index.json",
];

/// The newest stable uv at the time of writing (24 November 2026): its sizes and SHA-256 are from the `.sha256` files of the release.
pub const UV_VERSION: &str = "0.13.10";
pub const UV_URL_BASE: &str = "https://github.com/astral-sh/uv/releases/download";

/// One uv archive of the release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UvAsset {
    pub name: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
}

/// By system, as [`LLAMA_ASSETS`]: the GNU builds on Linux, the MSVC ones on Windows.
pub const UV_ASSETS: &[(&str, UvAsset)] = &[
    (
        "linux-x64",
        UvAsset {
            name: "uv-x86_64-unknown-linux-gnu.tar.gz",
            bytes: 17_113_138,
            sha256: "bf65ac1a0af10f92c522d91ac096c7c0a39657647b155577e7836c2cbbb4526c",
        },
    ),
    (
        "linux-arm64",
        UvAsset {
            name: "uv-aarch64-unknown-linux-gnu.tar.gz",
            bytes: 16_275_135,
            sha256: "14590f644805a6234ffe071154340669e38137f38e60aa9629690119704107d2",
        },
    ),
    (
        "darwin-x64",
        UvAsset {
            name: "uv-x86_64-apple-darwin.tar.gz",
            bytes: 17_489_953,
            sha256: "153e03197588204c04fc4c81cc4bafbfa4280222a385e4ee36a87aeec0ae63b4",
        },
    ),
    (
        "darwin-arm64",
        UvAsset {
            name: "uv-aarch64-apple-darwin.tar.gz",
            bytes: 14_700_626,
            sha256: "e419bf07533bdbf48795fc793601c834dd79db57a8c49ce8e25cfe3a8639958d",
        },
    ),
    (
        "win32-x64",
        UvAsset {
            name: "uv-x86_64-pc-windows-msvc.zip",
            bytes: 15_641_577,
            sha256: "297b3881fe1adfb922becc2c1613202abb41dc83ea5ff43d472aa087ca1f8683",
        },
    ),
    (
        "win32-arm64",
        UvAsset {
            name: "uv-aarch64-pc-windows-msvc.zip",
            bytes: 15_841_571,
            sha256: "f223bcd3fa010174ffeeb885cc1d5334bb81388640c65baa5b8b42b47017337e",
        },
    ),
];

/// The Python uv makes for learning (`uv venv --managed-python --python 3.12`).
pub const PYTHON_VERSION: &str = "3.12";

/// What learning's environments hold (PyTorch, the tokenizer, NumPy and safetensors): the text written in their `.packages` marker.
/// Another string means making the environment again.
pub const LEARN_PACKAGES: &str = "learn/1 torch>=2.4 tokenizers>=0.20 numpy safetensors>=0.4";
/// The markers of Hydor's environments (`server/suggest/pins.ts`): learning's own (`suggest/1`, also the graphics card's, with its CUDA tag
/// after it) and the suggestion environment with PyTorch added (`suggest/2`). An environment with one of these is taken over (python.rs).
pub const HYDOR_TRAIN_PACKAGES: &str = "suggest/1 torch>=2.4 tokenizers>=0.20 numpy safetensors>=0.4";
pub const HYDOR_SUGGEST_TORCH_PACKAGES: &str = "suggest/2 onnxruntime>=1.23 tokenizers>=0.20 numpy safetensors>=0.4 torch>=2.4";

fn table(rows: &[(&str, &[(&str, f64)])]) -> BTreeMap<String, BTreeMap<String, f64>> {
    rows.iter().map(|(plan, points)| (plan.to_string(), points.iter().map(|(p, t)| (p.to_string(), *t)).collect())).collect()
}

/// The small model's thresholds for this revision at precisions its calibration.json does not list (it has 0.3, 0.4 and 0.5):
/// 0.2 is Settings' More, 0.25 lies between; 0.55 and 0.6 reach the most an agent can set. As Hydor's
/// `SMALL_MODEL.calibration` (measured as the release's own were, on FLORES-200 devtest, 193 spaced languages x 20 sentences).
pub fn calibration() -> Calibration {
    table(&[
        ("mix", &[("0.2", 0.0798), ("0.25", 0.1374), ("0.55", 0.5963), ("0.6", 0.6958)]),
        ("llm", &[("0.2", 0.0937), ("0.25", 0.155), ("0.55", 0.6674), ("0.6", 0.8004)]),
        ("slm", &[("0.2", 0.1135), ("0.25", 0.1742), ("0.55", 0.6533), ("0.6", 0.7938)]),
    ])
}

/// Thresholds for the whole-word confidence (the word's chance over all its spellings: the engine's load option `word_conf = "marg"`), in
/// place of the release's table, which is of the confidence along the decoded tokens only. As Hydor's `SMALL_MODEL.calibrationMarg`.
pub fn calibration_marg() -> Calibration {
    table(&[
        ("mix", &[("0.2", 0.0826), ("0.25", 0.1364), ("0.3", 0.1998), ("0.4", 0.3405), ("0.5", 0.4875), ("0.55", 0.5797), ("0.6", 0.6877)]),
        ("llm", &[("0.2", 0.0915), ("0.25", 0.1554), ("0.3", 0.2314), ("0.4", 0.3749), ("0.5", 0.5478), ("0.55", 0.6451), ("0.6", 0.7618)]),
        ("slm", &[("0.2", 0.1117), ("0.25", 0.1739), ("0.3", 0.241), ("0.4", 0.3906), ("0.5", 0.5441), ("0.55", 0.635), ("0.6", 0.7504)]),
    ])
}

/// `<os>-<arch>` as Node.js names them, from Rust's names (`linux`/`macos`/`windows`, `x86_64`/`aarch64`).
pub fn system_key(os: &str, arch: &str) -> String {
    let os = match os {
        "macos" => "darwin",
        "windows" => "win32",
        o => o,
    };
    let arch = match arch {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        a => a,
    };
    format!("{os}-{arch}")
}

/// A file to download, owned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PinFile {
    pub from: String,
    pub name: String,
    pub bytes: u64,
    pub sha256: String,
}

impl From<&PinnedFile> for PinFile {
    fn from(f: &PinnedFile) -> Self {
        PinFile { from: f.from.into(), name: f.name.into(), bytes: f.bytes, sha256: f.sha256.into() }
    }
}

/// An archive of a program: its name, size and SHA-256 (llama.cpp's or uv's).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Archive {
    pub name: String,
    pub bytes: u64,
    pub sha256: String,
}

/// Everything pinned, owned, so that a test can use files of its own and a server of its own. [`Pins::real`] is the real one.
#[derive(Clone, Debug)]
pub struct Pins {
    pub llama_tag: String,
    /// By system key.
    pub llama_assets: BTreeMap<String, Archive>,
    pub llama_url_base: String,
    pub gguf_repo: String,
    pub gguf_revision: String,
    pub gguf_q8: PinFile,
    pub gguf_q4: PinFile,
    pub small_repo: String,
    pub small_revision: String,
    pub small_files: Vec<PinFile>,
    pub small_needs: Vec<String>,
    /// The word list (optional) and the revision of the small model's repository it is at (empty: not published yet).
    pub words: PinFile,
    pub words_revision: String,
    /// The sentence-correction release (adapter, gate, word list) and its revision (empty: not published yet).
    pub correct_repo: String,
    pub correct_revision: String,
    pub correct_files: Vec<PinFile>,
    pub uv_version: String,
    pub uv_assets: BTreeMap<String, Archive>,
    pub uv_url_base: String,
}

impl Pins {
    /// What the program downloads.
    pub fn real() -> Pins {
        let llama_assets = LLAMA_ASSETS
            .iter()
            .map(|(k, a)| (k.to_string(), Archive { name: a.name.into(), bytes: a.bytes, sha256: a.sha256.into() }))
            .collect();
        let uv_assets = UV_ASSETS
            .iter()
            .map(|(k, a)| (k.to_string(), Archive { name: a.name.into(), bytes: a.bytes, sha256: a.sha256.into() }))
            .collect();
        Pins {
            llama_tag: LLAMA_TAG.into(),
            llama_assets,
            llama_url_base: LLAMA_URL_BASE.into(),
            gguf_repo: GGUF_REPO.into(),
            gguf_revision: GGUF_REVISION.into(),
            gguf_q8: (&GGUF_Q8).into(),
            gguf_q4: (&GGUF_Q4).into(),
            small_repo: SMALL_MODEL_REPO.into(),
            small_revision: SMALL_MODEL_REVISION.into(),
            small_files: SMALL_MODEL_FILES.iter().map(PinFile::from).collect(),
            small_needs: SMALL_MODEL_NEEDS.iter().map(|s| s.to_string()).collect(),
            words: (&WORDS_FILE).into(),
            words_revision: WORDS_REVISION.into(),
            correct_repo: CORRECT_REPO.into(),
            correct_revision: CORRECT_REVISION.into(),
            correct_files: CORRECT_FILES.iter().map(PinFile::from).collect(),
            uv_version: UV_VERSION.into(),
            uv_assets,
            uv_url_base: UV_URL_BASE.into(),
        }
    }
}

impl Default for Pins {
    fn default() -> Self {
        Pins::real()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pins_are_whole() {
        assert_eq!(SMALL_MODEL_FILES.len(), 14);
        for need in SMALL_MODEL_NEEDS {
            assert!(SMALL_MODEL_FILES.iter().any(|f| f.name == *need), "{need} is in the release");
        }
        for f in SMALL_MODEL_FILES.iter().chain([&GGUF_Q8, &GGUF_Q4]) {
            assert_eq!(f.sha256.len(), 64, "{}", f.name);
            assert!(f.sha256.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)), "{}", f.name);
            assert!(f.bytes > 0);
        }
        assert_eq!(LLAMA_ASSETS.len(), 6);
        assert_eq!(UV_ASSETS.len(), 6);
        for ((k1, l), (k2, u)) in LLAMA_ASSETS.iter().zip(UV_ASSETS.iter()) {
            assert!(k1.contains('-') && k2.contains('-'));
            assert_eq!(l.sha256.len(), 64);
            assert_eq!(u.sha256.len(), 64);
        }
        for key in ["linux-x64", "linux-arm64", "darwin-x64", "darwin-arm64", "win32-x64", "win32-arm64"] {
            assert!(LLAMA_ASSETS.iter().any(|(k, _)| *k == key), "llama {key}");
            assert!(UV_ASSETS.iter().any(|(k, _)| *k == key), "uv {key}");
        }
        let total: u64 = SMALL_MODEL_FILES.iter().map(|f| f.bytes).sum();
        assert_eq!(
            total,
            34_523
                + 11_358
                + 690
                + 6_071
                + 580
                + 638
                + 920
                + 23_160_000
                + 4_482
                + 195_076_072
                + 2_864_722
                + 80_000_628
                + 4_606
                + 12_807_196
        );
    }

    #[test]
    fn the_word_list_is_pinned_and_not_a_need() {
        assert_eq!((WORDS_FILE.name, WORDS_FILE.from), ("words.bin", "words.bin"));
        assert_eq!(WORDS_FILE.sha256.len(), 64);
        assert!(!SMALL_MODEL_NEEDS.contains(&"words.bin") && !SMALL_MODEL_FILES.iter().any(|f| f.name == "words.bin"));
        assert!(WORDS_REVISION.is_empty() || words_published(WORDS_REVISION));
        assert!(words_published("db7f41395e51501c99b8896bf63c98e7e445a18b"));
        assert!(!words_published("") && !words_published("db7f41395e51") && !words_published(&"g".repeat(40)));
    }

    #[test]
    fn the_sentence_correction_release_is_pinned_and_not_published_yet() {
        assert_eq!(
            CORRECT_FILES.iter().map(|f| f.name).collect::<Vec<_>>(),
            ["grayling-0.8b-v2-adapter-f16.gguf", "gate.json", "vocab.bin"]
        );
        for f in CORRECT_FILES {
            assert_eq!((f.from, f.sha256.len()), (f.name, 64));
            assert!(f.bytes > 0 && f.sha256.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
        }
        assert!(CORRECT_REVISION.is_empty() || words_published(CORRECT_REVISION));
        assert_eq!(folder_name(CORRECT_PREFIX, "89abcdef0123456789abcdef0123456789abcdef"), "correct-89abcdef0123");
    }

    #[test]
    fn the_thresholds_are_hydors() {
        let c = calibration();
        assert_eq!(c.keys().collect::<Vec<_>>(), ["llm", "mix", "slm"]);
        assert_eq!(c["mix"]["0.6"], 0.6958);
        assert_eq!(c["slm"]["0.25"], 0.1742);
        let m = calibration_marg();
        assert_eq!(m["llm"].len(), 7);
        assert_eq!(m["slm"]["0.6"], 0.7504);
        assert_eq!(m["mix"]["0.2"], 0.0826);
        for table in c.values().chain(m.values()) {
            let mut pts: Vec<(f64, f64)> = table.iter().map(|(p, t)| (p.parse().unwrap(), *t)).collect();
            pts.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
            assert!(pts.windows(2).all(|w| w[1].1 > w[0].1), "thresholds rise with the precision: {pts:?}");
        }
    }

    #[test]
    fn system_keys() {
        assert_eq!(system_key("linux", "x86_64"), "linux-x64");
        assert_eq!(system_key("macos", "aarch64"), "darwin-arm64");
        assert_eq!(system_key("windows", "x86_64"), "win32-x64");
    }
}
