//! `grayling fetch` on its own: what the engine host's `grayling fetch` does, as a program of this crate (the tests run it; the
//! `grayling` program calls [`grayling_fetch::run_fetch`] itself).

fn main() -> std::process::ExitCode {
    grayling_fetch::run_fetch(std::io::stdin(), std::io::stdout())
}
