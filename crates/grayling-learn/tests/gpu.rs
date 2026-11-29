//! The choice of where to learn, as Hydor's suggest-test.ts checks gpu.ts: the setting, a Mac, the card with the most memory free
//! that is not busy, one no other program uses first, a model server's card shared while it stays idle, the cards the environment
//! leaves, the newest PyTorch build the driver supports, and nvidia-smi run for real (a stand-in program).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use grayling_learn::gpu::*;

const CARDS: &str = "0, NVIDIA GeForce RTX 4090, 21070, 0\n1, NVIDIA GeForce RTX 4090, 24082, 10\n2, NVIDIA GeForce RTX 3080, 3000, 0\n3, NVIDIA GeForce RTX 4090, 24066, 80";

type Calls = Arc<Mutex<Vec<Vec<String>>>>;

/// nvidia-smi as the rows and the driver's CUDA version say, noting what it was asked.
fn smi_of(rows: Option<&'static str>, cuda: &'static str, calls: Calls) -> Arc<Smi> {
    Arc::new(move |args: &[&str]| {
        calls.lock().unwrap().push(args.iter().map(|s| s.to_string()).collect());
        let rows = rows?;
        Some(if args.is_empty() {
            format!("Mon\n| NVIDIA-SMI 550.54     Driver Version: 550.54     CUDA Version: {cuda}     |\n")
        } else {
            rows.to_string()
        })
    })
}

fn opts(smi: Arc<Smi>) -> ChooseOptions {
    ChooseOptions {
        enabled: true,
        platform: Platform::Linux,
        arch: Arch::X64,
        env: GpuEnv::default(),
        smi: Some(smi),
        look_gap: Duration::ZERO,
    }
}

fn choose(f: impl FnOnce(&mut ChooseOptions)) -> Pick {
    let mut o = opts(smi_of(Some(CARDS), "12.4", Calls::default()));
    f(&mut o);
    choose_device(&o)
}

fn env(cvd: Option<&str>, gpus: Option<&str>) -> GpuEnv {
    GpuEnv { cuda_visible_devices: cvd.map(Into::into), gpus: gpus.map(Into::into), nvidia_smi: None }
}

fn cuda(name: &str, index: u32, free: u64, tag: &str) -> Pick {
    Pick { kind: Kind::Cuda, name: Some(name.into()), index: Some(index), free_mb: Some(free), why: None, tag: Some(tag.into()) }
}

#[test]
fn the_setting_a_mac_and_the_card_with_the_most_memory_free_that_is_not_busy() {
    let calls = Calls::default();
    let mut o = opts(smi_of(Some(CARDS), "12.4", calls.clone()));
    o.enabled = false;
    assert_eq!(choose_device(&o), Pick::cpu(), "the setting off: the processor, no reason");
    o.enabled = true;
    o.platform = Platform::Mac;
    o.arch = Arch::Arm64;
    assert_eq!(choose_device(&o), Pick { kind: Kind::Mps, name: Some("Apple silicon".into()), ..Pick::cpu() }, "a Mac with Apple silicon");
    assert_eq!(calls.lock().unwrap().len(), 0, "nvidia-smi was not asked about");
    o.arch = Arch::X64;
    assert_eq!(choose_device(&o).kind, Kind::Cpu);
    o.platform = Platform::Windows;
    o.arch = Arch::Arm64;
    assert_eq!(choose_device(&o).kind, Kind::Cpu);
    assert_eq!(
        choose_device(&ChooseOptions { platform: Platform::Other, ..opts(smi_of(Some(CARDS), "12.4", calls.clone())) }).why.as_deref(),
        Some("No graphics card support on this system")
    );
    assert_eq!(calls.lock().unwrap().len(), 0);
    let best = choose(|o| o.smi = Some(smi_of(Some(CARDS), "12.4", calls.clone())));
    assert_eq!(best, cuda("NVIDIA GeForce RTX 4090", 1, 24082, "cu124"), "card 1: the most free, under half busy");
    assert_eq!(calls.lock().unwrap()[0], ["--query-gpu=index,name,memory.free,utilization.gpu", "--format=csv,noheader,nounits"]);
    assert_eq!(choose(|o| o.platform = Platform::Windows).kind, Kind::Cuda, "Windows too");
    // The environment's CUDA_VISIBLE_DEVICES: only those listed; an empty list is none.
    assert_eq!(choose(|o| o.env = env(Some("0,3"), None)).index, Some(0), "of 0 and 3, the one with room and not busy");
    assert_eq!(choose(|o| o.env = env(Some("3,2,0"), None)).index, Some(0));
    let none = choose(|o| o.env = env(Some(""), None));
    assert_eq!(none.kind, Kind::Cpu);
    assert!(none.why.unwrap().contains("CUDA_VISIBLE_DEVICES"));
    assert!(choose(|o| o.env = env(Some("7"), None)).why.unwrap().contains("CUDA_VISIBLE_DEVICES"), "a number that is no card");
    assert!(
        choose(|o| o.env = env(Some("GPU-0a1b2c3d-1111"), None)).why.unwrap().contains("CUDA_VISIBLE_DEVICES"),
        "a card named by its id cannot be matched: none"
    );
    // Neither the card too full nor the one too busy.
    let room = choose(|o| o.env = env(Some("2,3"), None));
    assert_eq!(room.kind, Kind::Cpu);
    assert!(room.why.unwrap().contains("4 GB free"));
    let edge = |free: u64, util: u32| {
        let rows: &'static str = Box::leak(format!("0, Card, {free}, {util}").into_boxed_str());
        choose(|o| o.smi = Some(smi_of(Some(rows), "12.4", Calls::default())))
    };
    assert_eq!(edge(4096, 49).kind, Kind::Cuda, "4 GB free and 49% busy are enough");
    assert_eq!(edge(4095, 0).kind, Kind::Cpu, "a megabyte short");
    assert_eq!(edge(24000, 50).kind, Kind::Cpu, "half busy is too busy");
    let why = |rows: Option<&'static str>| choose(|o| o.smi = Some(smi_of(rows, "12.4", Calls::default()))).why.unwrap();
    assert!(why(None).contains("No NVIDIA"), "no nvidia-smi: no card");
    assert!(why(Some("")).contains("No NVIDIA"), "no card listed");
    assert!(why(Some("garbage\n0, Card, [N/A], [N/A]")).contains("No NVIDIA"), "a card that says nothing of its memory is left out");
    assert_eq!(
        why(Some("0, Card, 3000, 10")),
        "No graphics card has 4 GB free and is less than half busy (Card has 2.9 GB free and is 10% busy)"
    );
}

/// Cards as nvidia-smi answers them: the card query (counted: the k-th call gets `rows(k)`), the UUIDs, the programs, the header.
fn answer(rows: impl Fn(usize) -> Option<&'static str> + Send + Sync + 'static, apps: &'static str, calls: Arc<AtomicUsize>) -> Arc<Smi> {
    let uuids = "0, GPU-aaaa-0000\n1, GPU-bbbb-1111\n2, GPU-cccc-2222\n3, GPU-dddd-3333";
    Arc::new(move |args: &[&str]| {
        if args.is_empty() {
            return Some("| NVIDIA-SMI 550.54  Driver Version: 550.54  CUDA Version: 12.4 |".to_string());
        }
        if args[0].starts_with("--query-compute-apps") {
            return Some(apps.to_string());
        }
        if args[0] == "--query-gpu=index,uuid" {
            return Some(uuids.to_string());
        }
        let k = calls.fetch_add(1, Ordering::SeqCst);
        rows(k).map(str::to_string)
    })
}

fn fixed(rows: &'static str) -> impl Fn(usize) -> Option<&'static str> + Send + Sync + 'static {
    move |_| Some(rows)
}

#[test]
fn one_no_other_program_uses_comes_first_a_model_servers_card_is_shared_while_idle_and_the_gpus_variable_limits_the_cards() {
    let uuids = "0, GPU-aaaa-0000\n1, GPU-bbbb-1111\n2, GPU-cccc-2222\n3, GPU-dddd-3333";
    let mut want = BTreeMap::new();
    want.insert(1, 1530);
    want.insert(0, 200);
    assert_eq!(
        others_by_card(uuids, "GPU-bbbb-1111, 1530\nGPU-bbbb-1111, 386\nGPU-aaaa-0000, 200\nnonsense\nGPU-zzzz, 9000"),
        want,
        "the largest program on each card; unknown cards and lines passed over"
    );
    let on = |apps: &'static str| choose(|o| o.smi = Some(answer(fixed(CARDS), apps, Arc::default())));
    assert_eq!(on("GPU-bbbb-1111, 1530").index, Some(0), "card 1 holds a model server: the next card with room");
    assert_eq!(on("GPU-bbbb-1111, 300").index, Some(1), "a desktop's small use leaves the card in");
    let servers_on_both = "GPU-aaaa-0000, 4000\nGPU-bbbb-1111, 1024";
    let spare = GPU_SPARE_MB;
    // Both servers idle: card 1 has the most free, and the run may take what is free less the spare.
    let shared = choose(|o| o.smi = Some(answer(fixed(CARDS), servers_on_both, Arc::default())));
    assert_eq!(
        shared,
        cuda("NVIDIA GeForce RTX 4090", 1, 24082 - spare, "cu124"),
        "a model server on each of cards 0 and 1, both idle: card 1 is shared"
    );
    // A busy server's card is passed over for an idle one; 19% busy still counts as idle, 20% does not.
    let busy = "0, NVIDIA GeForce RTX 4090, 21070, 0\n1, NVIDIA GeForce RTX 4090, 24082, 25";
    assert_eq!(
        choose(|o| o.smi = Some(answer(fixed(busy), servers_on_both, Arc::default()))),
        cuda("NVIDIA GeForce RTX 4090", 0, 21070 - spare, "cu124"),
        "card 1 is 25% busy under its server: card 0, idle, is shared"
    );
    let nearly = "0, NVIDIA GeForce RTX 4090, 21070, 19\n1, NVIDIA GeForce RTX 4090, 24082, 45";
    assert_eq!(
        choose(|o| o.smi = Some(answer(fixed(nearly), servers_on_both, Arc::default()))).index,
        Some(0),
        "one point under the busy limit is still idle"
    );
    // Every server's card busy: not shared, the processor, and the why says so. Exactly at the limit is busy.
    let all_busy = "0, NVIDIA GeForce RTX 4090, 21070, 20\n1, NVIDIA GeForce RTX 4090, 24082, 45";
    let both_busy = choose(|o| o.smi = Some(answer(fixed(all_busy), servers_on_both, Arc::default())));
    assert_eq!(both_busy.kind, Kind::Cpu, "every card a model server is on is busy: the processor");
    assert!(both_busy.why.unwrap().contains("model server on it that is busy"));
    // Room beside the server: 6 GB free is enough to share (the run takes 4 GB); 6143 MiB is not.
    let one = choose(|o| o.smi = Some(answer(fixed("0, Card, 6144, 0"), "GPU-aaaa-0000, 4000", Arc::default())));
    assert_eq!(one, cuda("Card", 0, 4096, "cu124"), "a server on the only card, 6 GB free: shared, the run takes 4 GB");
    let tight = choose(|o| o.smi = Some(answer(fixed("0, Card, 6143, 0"), "GPU-aaaa-0000, 4000", Arc::default())));
    assert_eq!(tight.kind, Kind::Cpu, "a server on the only card, 6143 MiB free: not shared");
    assert!(tight.why.unwrap().contains("too little memory"));
    // The looks: a shared card is looked at GPU_SHARED_LOOKS times, and each look must show it idle with room.
    const IDLE: &str = "0, NVIDIA GeForce RTX 4090, 21070, 0\n1, NVIDIA GeForce RTX 4090, 24082, 10";
    const CARD1_60: &str = "0, NVIDIA GeForce RTX 4090, 21070, 0\n1, NVIDIA GeForce RTX 4090, 24082, 60";
    const BOTH_BUSY: &str = "0, NVIDIA GeForce RTX 4090, 21070, 25\n1, NVIDIA GeForce RTX 4090, 24082, 30";
    const CARD1_LOW: &str = "0, NVIDIA GeForce RTX 4090, 21070, 0\n1, NVIDIA GeForce RTX 4090, 5000, 10";
    let looks = |rows: Vec<Option<&'static str>>| move |k: usize| rows[k.min(rows.len() - 1)];
    let calls = Arc::new(AtomicUsize::new(0));
    let all_idle = choose(|o| o.smi = Some(answer(looks(vec![Some(IDLE)]), servers_on_both, calls.clone())));
    assert_eq!(all_idle.index, Some(1), "three looks, all idle: card 1 is shared");
    assert_eq!(all_idle.free_mb, Some(24082 - spare));
    assert_eq!(calls.load(Ordering::SeqCst), GPU_SHARED_LOOKS, "the card was asked about once for each look");
    let pick = |rows: Vec<Option<&'static str>>| choose(|o| o.smi = Some(answer(looks(rows), servers_on_both, Arc::default())));
    assert_eq!(pick(vec![Some(IDLE), Some(CARD1_60), Some(IDLE)]).index, Some(0), "card 1 at 60% in one look: card 0 is chosen");
    let busy_last = pick(vec![Some(IDLE), Some(IDLE), Some(BOTH_BUSY)]);
    assert_eq!(busy_last.kind, Kind::Cpu, "both cards busy in the last look: the processor");
    assert!(busy_last.why.unwrap().contains("model server on it that is busy"));
    assert_eq!(pick(vec![Some(IDLE), Some(IDLE), Some(CARD1_LOW)]).index, Some(0), "card 1 down to 5000 MiB free in a later look: card 0");
    assert_eq!(pick(vec![Some(IDLE), None, Some(IDLE)]).index, Some(1), "a look that cannot be read is passed over: card 1 still");
    let quiet = Arc::new(AtomicUsize::new(0));
    assert_eq!(
        choose(|o| o.smi = Some(answer(looks(vec![Some(IDLE)]), "", quiet.clone()))).index,
        Some(1),
        "no model server: card 1, not shared"
    );
    assert_eq!(quiet.load(Ordering::SeqCst), 1, "a card no other program uses is asked about once only");
    // worst_of: each card is the least free and the most busy of the looks; no looks, no cards.
    let g = |free, util| GpuInfo { index: 0, name: "A".into(), free_mb: free, util };
    assert_eq!(worst_of(&[vec![g(10000, 0.0)], vec![g(8000, 15.0)], vec![g(9000, 5.0)]]), vec![g(8000, 15.0)]);
    assert_eq!(worst_of(&[]), vec![], "no looks: no cards");
    // GRAYLING_GPUS: only the cards it lists, together with CUDA_VISIBLE_DEVICES.
    assert_eq!(choose(|o| o.env = env(None, Some("0"))).index, Some(0));
    assert!(choose(|o| o.env = env(None, Some("2,3"))).why.unwrap().contains("4 GB free"), "the listed cards are too full or too busy");
    assert!(choose(|o| o.env = env(Some("0,3"), Some("1"))).why.unwrap().contains("GRAYLING_GPUS"), "the two lists leave nothing");
    assert_eq!(choose(|o| o.env = env(Some("0,3"), Some("0,1"))).index, Some(0), "what both lists leave");
}

#[test]
fn the_newest_pytorch_build_the_driver_supports() {
    for (cuda, tag) in [
        ("13.2", "cu130"),
        ("13.0", "cu130"),
        ("12.9", "cu129"),
        ("12.8", "cu128"),
        ("12.7", "cu126"),
        ("12.6", "cu126"),
        ("12.5", "cu124"),
        ("12.1", "cu121"),
        ("11.8", "cu118"),
    ] {
        let p = choose(|o| o.smi = Some(smi_of(Some(CARDS), cuda, Calls::default())));
        assert_eq!(p.tag.as_deref(), Some(tag), "CUDA {cuda}");
    }
    let old = choose(|o| o.smi = Some(smi_of(Some(CARDS), "11.7", Calls::default())));
    assert_eq!(old.kind, Kind::Cpu);
    assert!(old.why.unwrap().contains("too old"));
    let nover: Arc<Smi> = Arc::new(|a: &[&str]| Some(if a.is_empty() { "no version here".into() } else { CARDS.to_string() }));
    assert!(choose(|o| o.smi = Some(nover)).why.unwrap().contains("CUDA version"));
    assert_eq!(parse_cuda("Driver Version: 595.91.07      CUDA Version: 13.2"), Some((13, 2)));
    assert_eq!(parse_cuda("cuda version: 12.4"), Some((12, 4)));
    assert_eq!(parse_cuda("nothing"), None);
    assert_eq!(wheel_tag((10, 2)), None);
    assert_eq!(
        parse_gpus("0, NVIDIA A100, SXM4, 40000, 1\n"),
        vec![GpuInfo { index: 0, name: "NVIDIA A100, SXM4".into(), free_mb: 40000, util: 1.0 }],
        "a name with a comma"
    );
    assert_eq!(visible_cards(None), None);
    assert_eq!(visible_cards(Some(" 1, 3 ")), Some(vec![1, 3]));
    assert_eq!(visible_cards(Some("0,GPU-abc,2")), Some(vec![0]), "CUDA reads up to the first entry it cannot");
    assert_eq!(visible_cards(Some("")), Some(vec![]));
    assert!(best_gpu(&[], None, &BTreeMap::new()).is_err());
    // An environment made for an older CUDA suits a driver that has moved on, not one that went back.
    assert!(tag_suits("cu126", "cu130"));
    assert!(tag_suits("cu126", "cu126"));
    assert!(!tag_suits("cu130", "cu126"));
    assert!(!tag_suits("cpu", "cu126"));
}

#[cfg(unix)]
#[test]
fn nvidia_smi_is_run_for_real_with_a_stand_in_program_and_its_answers_are_used() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let exe = d.path().join("nvidia-smi");
    let rows = CARDS.split('\n').map(|r| format!("'{r}'")).collect::<Vec<_>>().join(" ");
    std::fs::write(&exe, format!("#!/bin/sh\nif [ -n \"$1\" ]; then printf '%s\\n' {rows}; else echo '| NVIDIA-SMI 560.35  Driver Version: 560.35  CUDA Version: 12.6 |'; fi\n")).unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut o = ChooseOptions::here(true);
    o.platform = Platform::Linux;
    o.arch = Arch::X64;
    o.env = GpuEnv { cuda_visible_devices: Some("0,2".into()), gpus: None, nvidia_smi: Some(exe) };
    assert_eq!(choose_device(&o), cuda("NVIDIA GeForce RTX 4090", 0, 21070, "cu126"));
    o.env = GpuEnv { cuda_visible_devices: None, gpus: None, nvidia_smi: Some("/nonexistent/nvidia-smi".into()) };
    assert!(choose_device(&o).why.unwrap().contains("No NVIDIA"));
    // A program that fails, or hangs on arguments it does not know, is no card (the failing one at once).
    let bad = d.path().join("bad-smi");
    std::fs::write(&bad, "#!/bin/sh\nexit 9\n").unwrap();
    std::fs::set_permissions(&bad, std::fs::Permissions::from_mode(0o755)).unwrap();
    o.env.nvidia_smi = Some(bad);
    assert!(choose_device(&o).why.unwrap().contains("No NVIDIA"));
    assert!(nvidia_smi(&[], Some(&d.path().join("nope"))).is_none());
}
