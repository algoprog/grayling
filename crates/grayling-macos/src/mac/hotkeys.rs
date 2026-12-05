//! Carbon hotkeys (`RegisterEventHotKey`): the only way the app sees a key, and only the four it may hold (Tab, →, Esc, Ctrl+Space), only
//! while a suggestion shows. No event tap, no key listening: macOS itself matches the key and tells us it was pressed (and swallows it).
//!
//! Everything here runs on the main thread (registration and the event handler both belong to it). `RegisterEventHotKey` may refuse (a key
//! another program holds, secure input); that is reported once per key until it works.
//!
//! # Why the `unsafe` here is sound
//! The declarations are Carbon's (`<Carbon/HIToolbox/Events.h>`), with the types as C has them. The handler is a plain function that reads
//! the hotkey's id from the event with `GetEventParameter` into a struct of the right size, and sends on a channel kept in a static.

use super::report::{self, Report};
use grayling_app::system::{Event, Key};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::mpsc::Sender;

type OsStatus = i32;
type EventHotKeyRef = *mut c_void;
type EventHandlerRef = *mut c_void;
type EventRef = *mut c_void;
type EventTargetRef = *mut c_void;
type EventHandlerCallRef = *mut c_void;
type EventHandlerUpp = extern "C" fn(EventHandlerCallRef, EventRef, *mut c_void) -> OsStatus;

#[repr(C)]
#[derive(Clone, Copy)]
struct EventHotKeyId {
    signature: u32,
    id: u32,
}

#[repr(C)]
struct EventTypeSpec {
    event_class: u32,
    event_kind: u32,
}

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn RegisterEventHotKey(
        key_code: u32,
        modifiers: u32,
        id: EventHotKeyId,
        target: EventTargetRef,
        options: u32,
        out: *mut EventHotKeyRef,
    ) -> OsStatus;
    fn UnregisterEventHotKey(r: EventHotKeyRef) -> OsStatus;
    fn GetApplicationEventTarget() -> EventTargetRef;
    fn InstallEventHandler(
        target: EventTargetRef,
        handler: EventHandlerUpp,
        num_types: u32,
        list: *const EventTypeSpec,
        user_data: *mut c_void,
        out: *mut EventHandlerRef,
    ) -> OsStatus;
    fn GetEventParameter(
        event: EventRef,
        name: u32,
        desired_type: u32,
        actual_type: *mut u32,
        buffer_size: usize,
        actual_size: *mut usize,
        data: *mut c_void,
    ) -> OsStatus;
    /// Whether any program has asked for secure keyboard input (a password box somewhere): hotkeys are not delivered then.
    pub fn IsSecureEventInputEnabled() -> u8;
}

/// `'GRAY'`.
const SIGNATURE: u32 = 0x4752_4159;
/// `'keyb'`.
const EVENT_CLASS_KEYBOARD: u32 = 0x6B65_7962;
const EVENT_HOTKEY_PRESSED: u32 = 5;
/// `'----'`, the direct object of an event.
const PARAM_DIRECT_OBJECT: u32 = 0x2D2D_2D2D;
/// `'hkid'`.
const TYPE_HOTKEY_ID: u32 = 0x686B_6964;
const EVENT_NOT_HANDLED: OsStatus = -9874;

/// Whether secure event input is on (some program holds a password box).
pub fn secure_input() -> bool {
    // SAFETY: a plain call.
    unsafe { IsSecureEventInputEnabled() != 0 }
}

static SENDER: Mutex<Option<Sender<Event>>> = Mutex::new(None);

/// Where a hotkey press goes.
pub fn set_sender(tx: Option<Sender<Event>>) {
    if let Ok(mut s) = SENDER.lock() {
        *s = tx;
    }
}

extern "C" fn on_hotkey(_next: EventHandlerCallRef, event: EventRef, _user: *mut c_void) -> OsStatus {
    let mut id = EventHotKeyId { signature: 0, id: 0 };
    // SAFETY: `id` is a struct of the size given, which is what `typeEventHotKeyID` is.
    let st = unsafe {
        GetEventParameter(
            event,
            PARAM_DIRECT_OBJECT,
            TYPE_HOTKEY_ID,
            std::ptr::null_mut(),
            std::mem::size_of::<EventHotKeyId>(),
            std::ptr::null_mut(),
            (&mut id as *mut EventHotKeyId).cast(),
        )
    };
    if st != 0 || id.signature != SIGNATURE {
        return EVENT_NOT_HANDLED;
    }
    if id.id == crate::logic::IMPROVE_HOTKEY_ID {
        report::emit_with(|| Report::new("hotkey").name("key", "improve").flag("secure_input", secure_input()));
        if let Ok(s) = SENDER.lock()
            && let Some(tx) = s.as_ref()
        {
            let _ = tx.send(Event::Improve);
        }
        return 0;
    }
    let Some(key) = crate::logic::key_of_hotkey_id(id.id) else { return EVENT_NOT_HANDLED };
    report::emit_with(|| Report::new("hotkey").name("key", key_name(key)).flag("secure_input", secure_input()));
    if let Ok(s) = SENDER.lock()
        && let Some(tx) = s.as_ref()
    {
        let _ = tx.send(Event::Key(key));
    }
    0
}

pub fn key_name(k: Key) -> &'static str {
    match k {
        Key::Tab => "tab",
        Key::Right => "right",
        Key::Escape => "escape",
        Key::CtrlSpace => "ctrl+space",
    }
}

#[derive(Default)]
struct Held {
    handler: Option<EventHandlerRef>,
    keys: HashMap<Key, EventHotKeyRef>,
    /// Keys that macOS refused: reported once.
    refused: Vec<Key>,
    /// The shortcut of Improve as it is held (the key code and the modifiers), and the registration.
    improve: Option<((u16, u32), EventHotKeyRef)>,
    improve_refused: bool,
}

thread_local! {
    /// Only the main thread touches this.
    static HELD: RefCell<Held> = RefCell::new(Held::default());
}

fn install_handler(h: &mut Held) -> bool {
    if h.handler.is_some() {
        return true;
    }
    let spec = EventTypeSpec { event_class: EVENT_CLASS_KEYBOARD, event_kind: EVENT_HOTKEY_PRESSED };
    let mut out: EventHandlerRef = std::ptr::null_mut();
    // SAFETY: `spec` and `out` live through the call; the handler is a function that lives for the whole program.
    let st = unsafe { InstallEventHandler(GetApplicationEventTarget(), on_hotkey, 1, &spec, std::ptr::null_mut(), &mut out) };
    if st != 0 {
        report::emit(Report::new("hotkey_handler").int("status", st as i64).flag("installed", false));
        return false;
    }
    h.handler = Some(out);
    true
}

/// Holds exactly `keys` (main thread). A key that cannot be held is reported once, with the status macOS gave.
pub fn arm(keys: &[Key]) {
    HELD.with(|h| {
        let mut h = h.borrow_mut();
        // Release what is no longer wanted.
        let drop: Vec<Key> = h.keys.keys().copied().filter(|k| !keys.contains(k)).collect();
        for k in drop {
            if let Some(r) = h.keys.remove(&k) {
                // SAFETY: `r` came from `RegisterEventHotKey` and is released once.
                unsafe { UnregisterEventHotKey(r) };
            }
        }
        if keys.is_empty() {
            report::emit(Report::new("armed").int("count", 0));
            return;
        }
        if !install_handler(&mut h) {
            return;
        }
        for &k in keys {
            if h.keys.contains_key(&k) {
                continue;
            }
            let (code, mods) = crate::logic::hotkey_of(k);
            let mut r: EventHotKeyRef = std::ptr::null_mut();
            // SAFETY: `r` is a valid slot; on success it holds the hotkey, which is released by `UnregisterEventHotKey` above or in `release`.
            let st = unsafe {
                RegisterEventHotKey(
                    u32::from(code),
                    mods,
                    EventHotKeyId { signature: SIGNATURE, id: crate::logic::hotkey_id(k) },
                    GetApplicationEventTarget(),
                    0,
                    &mut r,
                )
            };
            if st == 0 && !r.is_null() {
                h.keys.insert(k, r);
                h.refused.retain(|x| *x != k);
            } else if !h.refused.contains(&k) {
                h.refused.push(k);
                report::emit(Report::new("hotkey_refused").name("key", key_name(k)).int("status", st as i64));
            }
        }
        let mut held: Vec<&'static str> = h.keys.keys().map(|k| key_name(*k)).collect();
        held.sort_unstable();
        report::emit(Report::new("armed").int("count", held.len() as i64).name("keys", &held.join(",")));
    });
}

/// Holds the shortcut of Improve (`Some((key code, Carbon modifiers))`), or lets it go (main thread). Refused once, with the status, when another
/// program holds it.
pub fn arm_improve(chord: Option<(u16, u32)>) {
    HELD.with(|h| {
        let mut h = h.borrow_mut();
        if h.improve.as_ref().map(|(c, _)| *c) == chord {
            return;
        }
        if let Some((_, r)) = h.improve.take() {
            // SAFETY: `r` came from `RegisterEventHotKey` and is released once.
            unsafe { UnregisterEventHotKey(r) };
        }
        let Some((code, mods)) = chord else {
            h.improve_refused = false;
            return;
        };
        if !install_handler(&mut h) {
            return;
        }
        let mut r: EventHotKeyRef = std::ptr::null_mut();
        // SAFETY: as in `arm`.
        let st = unsafe {
            RegisterEventHotKey(
                u32::from(code),
                mods,
                EventHotKeyId { signature: SIGNATURE, id: crate::logic::IMPROVE_HOTKEY_ID },
                GetApplicationEventTarget(),
                0,
                &mut r,
            )
        };
        if st == 0 && !r.is_null() {
            h.improve = Some(((code, mods), r));
            h.improve_refused = false;
            report::emit(Report::new("improve_armed").int("code", i64::from(code)).int("modifiers", i64::from(mods)));
        } else if !h.improve_refused {
            h.improve_refused = true;
            report::emit(Report::new("hotkey_refused").name("key", "improve").int("status", st as i64));
        }
    });
}

/// Releases one key for a moment (the system types it into the program meanwhile), and says whether it was held.
pub fn release_one(k: Key) -> bool {
    HELD.with(|h| {
        let mut h = h.borrow_mut();
        match h.keys.remove(&k) {
            Some(r) => {
                // SAFETY: as in `arm`.
                unsafe { UnregisterEventHotKey(r) };
                true
            }
            None => false,
        }
    })
}

/// Releases every key, and the shortcut of Improve (main thread).
pub fn release_all() {
    arm(&[]);
    arm_improve(None);
}
