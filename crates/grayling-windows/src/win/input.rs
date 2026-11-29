//! Typing into the program with `SendInput`: text as Unicode units, single keys, and the care for modifiers that are held.
//!
//! Everything sent carries [`OURS`] in `dwExtraInfo`, so that what we typed can be told from what the person typed (nothing here listens:
//! this is only the mark on our own output, for the tests and for anyone who looks at the stream).

use grayling_app::system::Key;
use std::time::{Duration, Instant};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP,
    KEYEVENTF_UNICODE, SendInput, VIRTUAL_KEY, VK_BACK, VK_CONTROL, VK_LWIN, VK_MENU, VK_RETURN, VK_RIGHT, VK_RWIN, VK_SHIFT,
};

/// "GRAY": the mark in `dwExtraInfo` of everything we send.
pub const OURS: usize = 0x4752_4159;

/// How long to wait for the person to let go of a modifier before it is lifted in the input.
pub const MODIFIER_WAIT: Duration = Duration::from_millis(150);

fn key_input(vk: VIRTUAL_KEY, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: OURS } },
    }
}

/// What the last `SendInput` did, as a line of facts (counts and codes, never the text): the harness logs it after each insert.
static LAST_SEND: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

pub fn last_send() -> String {
    LAST_SEND.lock().map(|s| s.clone()).unwrap_or_default()
}

/// The foreground window as facts: its pid and class, and the class of the window that has the keyboard focus in its thread.
fn foreground_facts() -> String {
    use windows::Win32::UI::WindowsAndMessaging::{GUITHREADINFO, GetForegroundWindow, GetGUIThreadInfo};
    // SAFETY: plain window queries; the GUITHREADINFO has its size set and outlives the call.
    unsafe {
        let fg = GetForegroundWindow();
        let mut g = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        let focus = if GetGUIThreadInfo(0, &mut g).is_ok() { g.hwndFocus } else { Default::default() };
        format!(
            "fg pid={} class={} focus class={}",
            crate::win::proc::pid_of_window(fg),
            crate::win::classic::class_of(fg),
            if focus.is_invalid() { String::new() } else { crate::win::classic::class_of(focus) }
        )
    }
}

fn send(inputs: &[INPUT]) -> bool {
    if inputs.is_empty() {
        return true;
    }
    // SAFETY: `inputs` is a slice of fully initialised INPUT structures and the size is that of one INPUT, as SendInput requires.
    let (n, err) = unsafe {
        let n = SendInput(inputs, std::mem::size_of::<INPUT>() as i32);
        (n, windows::Win32::Foundation::GetLastError().0)
    };
    if let Ok(mut l) = LAST_SEND.lock() {
        *l = format!("sent {n} of {} inputs lasterror={err} {}", inputs.len(), foreground_facts());
    }
    n as usize == inputs.len()
}

/// The inputs that type one UTF-16 unit as Unicode: down and up.
fn unit_inputs(u: u16) -> [INPUT; 2] {
    [key_input(VIRTUAL_KEY(0), u, KEYEVENTF_UNICODE), key_input(VIRTUAL_KEY(0), u, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP)]
}

/// The inputs that type `text`: a Unicode down and up for each UTF-16 unit; `\n` is the Return key.
pub fn text_inputs(text: &str) -> Vec<INPUT> {
    let mut v = Vec::with_capacity(text.len() * 2);
    for u in text.encode_utf16() {
        if u == 0x0A {
            v.push(key_input(VK_RETURN, 0, KEYBD_EVENT_FLAGS(0)));
            v.push(key_input(VK_RETURN, 0, KEYEVENTF_KEYUP));
        } else {
            v.extend(unit_inputs(u));
        }
    }
    v
}

const MODIFIERS: [VIRTUAL_KEY; 4] = [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN];

fn held() -> Vec<VIRTUAL_KEY> {
    let mut v = Vec::new();
    for m in MODIFIERS.into_iter().chain([VK_RWIN]) {
        // SAFETY: GetAsyncKeyState takes a virtual-key code and returns the key's state; no pointers.
        if unsafe { GetAsyncKeyState(m.0 as i32) } < 0 {
            v.push(m);
        }
    }
    v
}

/// Waits (up to [`MODIFIER_WAIT`]) until no modifier is held; the ones still held then, so that they are lifted in the input.
pub fn wait_modifiers_released() -> Vec<VIRTUAL_KEY> {
    let t0 = Instant::now();
    loop {
        let h = held();
        if h.is_empty() || t0.elapsed() >= MODIFIER_WAIT {
            return h;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Types `inputs` as a person would, with no modifier held down while it does: the person's Ctrl (Ctrl+Space was how the word was
/// taken) is waited for, else lifted and pressed again after. `Ok(held)` says which modifiers had to be lifted.
pub fn send_clean(inputs: &[INPUT]) -> Result<Vec<VIRTUAL_KEY>, ()> {
    let still = wait_modifiers_released();
    let mut all = Vec::with_capacity(inputs.len() + still.len() * 2);
    for m in &still {
        all.push(key_input(*m, 0, KEYEVENTF_KEYUP));
    }
    all.extend_from_slice(inputs);
    for m in &still {
        all.push(key_input(*m, 0, KEYBD_EVENT_FLAGS(0)));
    }
    if send(&all) { Ok(still) } else { Err(()) }
}

/// Types `text` at the caret.
pub fn type_text(text: &str) -> bool {
    send_clean(&text_inputs(text)).is_ok()
}

fn tap(vk: VIRTUAL_KEY, extended: bool) -> [INPUT; 2] {
    let e = if extended { KEYEVENTF_EXTENDEDKEY } else { KEYBD_EVENT_FLAGS(0) };
    [key_input(vk, 0, e), key_input(vk, 0, e | KEYEVENTF_KEYUP)]
}

/// `n` Backspaces, then `text`, then `back` presses of the left... (see `classic_replace`): the keys of a replacement without a range.
pub fn backspaces(n: usize) -> Vec<INPUT> {
    (0..n).flat_map(|_| tap(VK_BACK, false)).collect()
}

/// `n` presses of the Right arrow key.
pub fn rights(n: usize) -> Vec<INPUT> {
    (0..n).flat_map(|_| tap(VK_RIGHT, true)).collect()
}

/// The key a person pressed, typed into the program (a hotkey that was swallowed). For Ctrl+Space the Ctrl is held by the person
/// still: only when it is not, it is pressed here.
pub fn type_key(k: Key) -> bool {
    let (vk, ext, with) = crate::keys::typed_as(k);
    let ctrl_down = held().contains(&VK_CONTROL);
    let with = with.filter(|_| !ctrl_down);
    let mut v = Vec::new();
    if let Some(m) = with {
        v.push(key_input(VIRTUAL_KEY(m as u16), 0, KEYBD_EVENT_FLAGS(0)));
    }
    v.extend(tap(VIRTUAL_KEY(vk as u16), ext));
    if let Some(m) = with {
        v.push(key_input(VIRTUAL_KEY(m as u16), 0, KEYEVENTF_KEYUP));
    }
    send(&v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_down_and_up_for_each_unit() {
        let v = text_inputs("a😀\n");
        // a: 2, 😀: 2 units = 4, \n: 2
        assert_eq!(v.len(), 8);
        // SAFETY: the union holds a KEYBDINPUT, as every input here was made.
        let ki = unsafe { v[0].Anonymous.ki };
        assert_eq!(ki.wScan, 'a' as u16);
        assert_eq!(ki.dwExtraInfo, OURS);
        assert!(ki.dwFlags.contains(KEYEVENTF_UNICODE));
    }
}
