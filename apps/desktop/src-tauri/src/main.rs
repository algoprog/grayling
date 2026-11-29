// No console window on Windows (the program's output for `--version` is attached to the parent's console by hand).
#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    grayling_desktop::run();
}
