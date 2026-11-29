//! What can be checked on a Mac without Accessibility permission, run by the e2e workflow before the harness: the API answers with codes
//! that have names, the system can be made, and the hotkey and typing tables are what Apple's are.
#![cfg(target_os = "macos")]

use grayling_macos::MacSystem;
use grayling_macos::ax::{self, AxError, Element};
use grayling_macos::logic;

#[test]
fn errors_have_names() {
    for code in [-25200, -25201, -25202, -25203, -25204, -25205, -25206, -25207, -25208, -25209, -25210, -25211, -25212, -25213, -25214] {
        assert_ne!(AxError(code).name(), "unknown AXError", "AXError {code} has no name");
    }
}

#[test]
fn the_system_wide_element_answers_with_a_value_or_a_named_error() {
    let trusted = ax::trusted();
    let sys = Element::system_wide();
    match sys.attr("AXFocusedUIElement") {
        Ok(_) => println!("trusted={trusted}: the system-wide element has a focused element"),
        Err(e) => {
            println!("trusted={trusted}: AXFocusedUIElement gave {e:?}");
            assert_ne!(e.name(), "unknown AXError", "unnamed error {}", e.0);
        }
    }
}

#[test]
fn a_system_can_be_made_and_asked_for_its_permission() {
    let s = MacSystem::new();
    use grayling_app::system::System;
    assert_eq!(s.permission(), ax::trusted());
    assert_eq!(s.read_limit(), std::time::Duration::from_millis(250));
}

#[test]
fn the_hotkeys_are_apples_virtual_key_codes() {
    use grayling_app::system::Key;
    // Tab 0x30, Space 0x31, Escape 0x35, Right arrow 0x7C (Carbon `kVK_*`).
    assert_eq!(logic::hotkey_of(Key::Tab).0, 0x30);
    assert_eq!(logic::hotkey_of(Key::CtrlSpace).0, 0x31);
    assert_eq!(logic::hotkey_of(Key::Escape).0, 0x35);
    assert_eq!(logic::hotkey_of(Key::Right).0, 0x7C);
    // `controlKey` is 1 << 12.
    assert_eq!(logic::hotkey_of(Key::CtrlSpace).1, 0x1000);
}
