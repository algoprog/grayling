//! Prints, ten times a second for the seconds given, what the hub thinks of the screen reader: `cargo run -p grayling-ibus --example a11y_probe 6`.
//! For looking at `a11y.rs` against a session bus with a fake `org.a11y.Bus` (tools/e2e/a11y_bus.py).
#[cfg(target_os = "linux")]
fn main() {
    let secs: u64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(5);
    let hub = grayling_ibus::hub::Hub::new(grayling_ibus::hub::Config::new(std::env::temp_dir().join("grayling-a11y-probe.json")));
    grayling_ibus::a11y::start(&hub);
    let mut last = None;
    let t0 = std::time::Instant::now();
    while t0.elapsed().as_secs() < secs {
        let now = hub.screen_reader();
        if last != Some(now) {
            println!("{:>5} ms: screen reader {now}", t0.elapsed().as_millis());
            last = Some(now);
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

#[cfg(not(target_os = "linux"))]
fn main() {}
