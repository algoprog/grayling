//! The hub: one thread with a message loop that holds what needs one.
//!
//! * the **hotkeys** (`RegisterHotKey` without modifiers, on a message-only window; Ctrl+Space for the person who chose it);
//! * the **WinEvents**, out of context: the foreground window, minimizing, desktop switches, the caret's and a window's location,
//!   value and text-selection changes. They say *that* something changed, never which key was pressed (docs/design.md, "Trust");
//! * the **session** (lock, disconnect) and **power** (suspend) notifications, on a hidden window of its own: `Event::Sleep`.
//!
//! The loop's thread talks to it through [`Hub`]: commands go in a queue and the thread is woken with a message; the call waits (briefly)
//! until they are done, so that `arm` has taken effect when it returns. Everything in a callback is wrapped in `catch_unwind`: a panic
//! must not cross into Windows.

use crate::diag::{Diag, Problem};
use crate::keys::{hotkey_id, hotkey_of, key_of_id};
use crate::win::com::{hr, wide};
use crate::win::emit::{Emitter, WM_FLUSH};
use grayling_app::system::{Event, Key};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{HPOWERNOTIFY, RegisterSuspendResumeNotification, UnregisterSuspendResumeNotification};
use windows::Win32::System::RemoteDesktop::{NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification, WTSUnRegisterSessionNotification};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
use windows::Win32::UI::Input::KeyboardAndMouse::{HOT_KEY_MODIFIERS, RegisterHotKey, UnregisterHotKey};
use windows::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, CreateWindowExW, DEVICE_NOTIFY_WINDOW_HANDLE, DefWindowProcW, DestroyWindow, DispatchMessageW,
    EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_TEXTSELECTIONCHANGED, EVENT_OBJECT_VALUECHANGE, EVENT_SYSTEM_DESKTOPSWITCH,
    EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZESTART, GA_ROOT, GetAncestor, GetForegroundWindow, GetMessageW, HWND_MESSAGE, KillTimer,
    MSG, OBJID_CARET, OBJID_WINDOW, PBT_APMSUSPEND, PostMessageW, PostThreadMessageW, RegisterClassExW, SetTimer, TranslateMessage,
    WINDOW_EX_STYLE, WINDOW_STYLE, WINEVENT_OUTOFCONTEXT, WM_APP, WM_DISPLAYCHANGE, WM_ENDSESSION, WM_HOTKEY, WM_POWERBROADCAST, WM_QUIT,
    WM_TIMER, WM_WTSSESSION_CHANGE, WNDCLASSEXW, WS_POPUP, WTS_SESSION_LOCK,
};
use windows::core::PCWSTR;

const WM_CMD: u32 = WM_APP + 1;
const TIMER_FLUSH: usize = 1;
const TIMER_PASS: usize = 2;
const FLUSH_MS: u32 = 6;
/// How long a hotkey that was passed on stays released, so that the key we type is not caught by it again.
const PASS_MS: u32 = 60;
/// What a command waits for its thread.
const CMD_WAIT: Duration = Duration::from_millis(400);

// The WTS session changes we take as "the screen is locked or left".
const WTS_CONSOLE_DISCONNECT: usize = 0x2;
const WTS_REMOTE_DISCONNECT: usize = 0x4;

enum Cmd {
    /// The hotkeys to hold.
    Arm(Vec<Key>),
    /// Let go of the hotkeys held (what is wanted stays), or take them again.
    Suspend,
    Resume,
    /// Release this key for a moment (it is typed into the program now).
    Pass(Key),
    /// The shortcut of Improve to hold (modifiers, virtual key), or none.
    Improve(Option<(u32, u32)>),
    Stop,
}

struct Queue {
    cmds: VecDeque<(Cmd, Sender<()>)>,
}

/// What the loop's thread holds of the hub.
pub struct Hub {
    queue: Arc<Mutex<Queue>>,
    thread_id: Arc<AtomicU32>,
    hwnd: Arc<std::sync::atomic::AtomicIsize>,
    join: Option<std::thread::JoinHandle<()>>,
}

impl Hub {
    /// Starts the thread; `Err` says why the windows or the loop could not be made.
    pub fn start(emitter: Emitter, diag: Diag) -> Result<Hub, String> {
        let queue = Arc::new(Mutex::new(Queue { cmds: VecDeque::new() }));
        let thread_id = Arc::new(AtomicU32::new(0));
        let hwnd = Arc::new(std::sync::atomic::AtomicIsize::new(0));
        let (ready_tx, ready_rx) = channel::<Result<(), String>>();
        let (q2, t2, h2) = (queue.clone(), thread_id.clone(), hwnd.clone());
        let join = std::thread::Builder::new()
            .name("grayling-hub".into())
            .spawn(move || {
                crate::win::perf::register("hub");
                let r = catch_unwind(AssertUnwindSafe(|| run(emitter, diag, q2, t2, h2, ready_tx.clone())));
                if r.is_err() {
                    let _ = ready_tx.send(Err("the hub thread panicked".into()));
                }
            })
            .map_err(|e| e.to_string())?;
        match ready_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(())) => Ok(Hub { queue, thread_id, hwnd, join: Some(join) }),
            Ok(Err(e)) => Err(e),
            Err(_) => Err("the hub thread did not start in 5 s".into()),
        }
    }

    fn call(&self, cmd: Cmd) -> bool {
        let (tx, rx) = channel();
        self.queue.lock().unwrap_or_else(|p| p.into_inner()).cmds.push_back((cmd, tx));
        let h = self.hwnd.load(Ordering::SeqCst);
        // SAFETY: PostMessageW with a window handle and plain integers.
        if h == 0 || unsafe { PostMessageW(Some(HWND(h as *mut _)), WM_CMD, WPARAM(0), LPARAM(0)) }.is_err() {
            return false;
        }
        rx.recv_timeout(CMD_WAIT).is_ok()
    }

    /// Holds exactly these hotkeys (and releases the others).
    pub fn arm(&self, keys: &[Key]) -> bool {
        self.call(Cmd::Arm(keys.to_vec()))
    }

    /// Holds the shortcut of Improve (`Some((modifiers, virtual key))`), or lets it go.
    pub fn improve(&self, chord: Option<(u32, u32)>) -> bool {
        self.call(Cmd::Improve(chord))
    }

    /// Lets go of the hotkeys held, for the time a replacement is typed (they would catch the keys we type).
    pub fn suspend(&self) -> bool {
        self.call(Cmd::Suspend)
    }

    pub fn resume(&self) -> bool {
        self.call(Cmd::Resume)
    }

    /// Releases `key` for a moment; the caller types it now. It is held again after [`PASS_MS`].
    pub fn release_for_pass(&self, key: Key) -> bool {
        self.call(Cmd::Pass(key))
    }

    /// Ends the thread: hotkeys, hooks and windows are released there.
    pub fn stop(&mut self) {
        let _ = self.call(Cmd::Stop);
        let t = self.thread_id.load(Ordering::SeqCst);
        if t != 0 {
            // SAFETY: PostThreadMessageW with a thread id and plain integers; a thread that is gone makes it fail, which is fine.
            unsafe {
                let _ = PostThreadMessageW(t, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

impl Drop for Hub {
    fn drop(&mut self) {
        if self.join.is_some() {
            self.stop();
        }
    }
}

// ---- the thread's own state: callbacks find it here (they run on this thread only)

struct State {
    emitter: Emitter,
    diag: Diag,
    queue: Arc<Mutex<Queue>>,
    desired: Vec<Key>,
    registered: Vec<Key>,
    /// The shortcut of Improve that is wanted, and the one that is held.
    improve: Option<(u32, u32)>,
    improve_held: Option<(u32, u32)>,
    suspended: bool,
    passing: Option<Key>,
    flush_timer: bool,
    msg_hwnd: HWND,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

impl State {
    /// Registers and releases hotkeys until what is held is what is wanted (minus what is suspended or passing).
    fn reconcile(&mut self) {
        let want: Vec<Key> =
            if self.suspended { Vec::new() } else { self.desired.iter().copied().filter(|k| Some(*k) != self.passing).collect() };
        for k in self.registered.clone() {
            if !want.contains(&k) {
                // SAFETY: unregisters a hotkey this window registered, on the thread that registered it.
                unsafe {
                    let _ = UnregisterHotKey(Some(self.msg_hwnd), hotkey_id(k));
                }
                self.registered.retain(|x| *x != k);
            }
        }
        for k in want {
            if self.registered.contains(&k) {
                continue;
            }
            let (mods, vk) = hotkey_of(k);
            // SAFETY: registers a hotkey for our message-only window, on the thread that owns it.
            let r = unsafe { RegisterHotKey(Some(self.msg_hwnd), hotkey_id(k), HOT_KEY_MODIFIERS(mods), vk) };
            match r {
                Ok(()) => {
                    self.registered.push(k);
                    self.diag.problem_cleared(&Problem::HotkeyTaken { key: k, code: 0 });
                    self.diag.fact(&format!("hotkey registered key={}", crate::keys::name(k)));
                }
                Err(e) => {
                    // SAFETY: GetLastError reads this thread's last error.
                    let code = unsafe { GetLastError().0 };
                    self.diag.fact(&format!("hotkey failed key={} hresult={}", crate::keys::name(k), hr(&e)));
                    self.diag.problem(Problem::HotkeyTaken { key: k, code });
                }
            }
        }
    }

    /// Holds the shortcut of Improve that is wanted (a taken one is said as a problem, as a key is).
    fn reconcile_improve(&mut self) {
        if self.improve_held != self.improve {
            if self.improve_held.take().is_some() {
                // SAFETY: unregisters a hotkey this window registered, on the thread that registered it.
                unsafe {
                    let _ = UnregisterHotKey(Some(self.msg_hwnd), crate::keys::IMPROVE_ID);
                }
            }
            if let Some((mods, vk)) = self.improve {
                // SAFETY: registers a hotkey for our message-only window, on the thread that owns it.
                match unsafe { RegisterHotKey(Some(self.msg_hwnd), crate::keys::IMPROVE_ID, HOT_KEY_MODIFIERS(mods), vk) } {
                    Ok(()) => {
                        self.improve_held = self.improve;
                        self.diag.fact("hotkey registered key=improve");
                    }
                    Err(e) => self.diag.fact(&format!("hotkey failed key=improve hresult={}", hr(&e))),
                }
            }
        }
    }

    fn run_cmd(&mut self, c: Cmd) -> bool {
        match c {
            Cmd::Improve(chord) => {
                self.improve = chord;
                self.reconcile_improve();
            }
            Cmd::Arm(keys) => {
                self.desired = keys;
                self.reconcile();
            }
            Cmd::Suspend => {
                self.suspended = true;
                self.reconcile();
            }
            Cmd::Resume => {
                self.suspended = false;
                self.reconcile();
            }
            Cmd::Pass(k) => {
                self.passing = Some(k);
                self.reconcile();
                // SAFETY: a timer on our own window.
                unsafe { SetTimer(Some(self.msg_hwnd), TIMER_PASS, PASS_MS, None) };
            }
            Cmd::Stop => {
                self.improve = None;
                self.reconcile_improve();
                self.desired.clear();
                self.suspended = false;
                self.passing = None;
                self.reconcile();
                return true;
            }
        }
        false
    }
}

// ---- window procedures and callbacks

unsafe extern "system" fn msg_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let r = catch_unwind(AssertUnwindSafe(|| on_message(hwnd, msg, wparam, lparam)));
    match r {
        // SAFETY: DefWindowProcW with the arguments we were called with.
        Ok(Some(l)) => l,
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn on_message(_hwnd: HWND, msg: u32, wparam: WPARAM, _lparam: LPARAM) -> Option<LRESULT> {
    match msg {
        WM_HOTKEY => {
            if wparam.0 as i32 == crate::keys::IMPROVE_ID {
                with_state(|s| s.emitter.send_now(Event::Improve));
            } else if let Some(k) = key_of_id(wparam.0 as i32) {
                with_state(|s| s.emitter.send_now(Event::Key(k)));
            }
            Some(LRESULT(0))
        }
        WM_CMD => {
            let mut stop = false;
            loop {
                let next = with_state(|s| s.queue.lock().unwrap_or_else(|p| p.into_inner()).cmds.pop_front()).flatten();
                let Some((cmd, done)) = next else { break };
                if with_state(|s| s.run_cmd(cmd)).unwrap_or(false) {
                    stop = true;
                }
                let _ = done.send(());
            }
            let _ = stop;
            Some(LRESULT(0))
        }
        WM_FLUSH => {
            with_state(|s| {
                if !s.flush_timer {
                    s.flush_timer = true;
                    // SAFETY: a timer on our own window.
                    unsafe { SetTimer(Some(s.msg_hwnd), TIMER_FLUSH, FLUSH_MS, None) };
                }
            });
            Some(LRESULT(0))
        }
        WM_TIMER => {
            match wparam.0 {
                TIMER_FLUSH => {
                    with_state(|s| {
                        s.flush_timer = false;
                        // SAFETY: kills our own timer.
                        unsafe {
                            let _ = KillTimer(Some(s.msg_hwnd), TIMER_FLUSH);
                        }
                        s.emitter.flush();
                    });
                }
                TIMER_PASS => {
                    with_state(|s| {
                        // SAFETY: kills our own timer.
                        unsafe {
                            let _ = KillTimer(Some(s.msg_hwnd), TIMER_PASS);
                        }
                        s.passing = None;
                        s.reconcile();
                    });
                }
                _ => {}
            }
            Some(LRESULT(0))
        }
        _ => None,
    }
}

unsafe extern "system" fn session_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let r = catch_unwind(AssertUnwindSafe(|| match msg {
        // The monitors changed (resolution, a screen plugged in or out): `screens()` looks again.
        WM_DISPLAYCHANGE => {
            crate::win::system::DISPLAY_GEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            with_state(|s| s.diag.fact("display change"));
            Some(LRESULT(0))
        }
        WM_WTSSESSION_CHANGE => {
            let w = wparam.0;
            if w == WTS_SESSION_LOCK as usize || w == WTS_CONSOLE_DISCONNECT || w == WTS_REMOTE_DISCONNECT {
                with_state(|s| {
                    s.diag.fact(&format!("session change={w}"));
                    s.emitter.post(Event::Sleep)
                });
            }
            Some(LRESULT(0))
        }
        WM_POWERBROADCAST => {
            if wparam.0 == PBT_APMSUSPEND as usize {
                with_state(|s| {
                    s.diag.fact("power suspend");
                    s.emitter.post(Event::Sleep)
                });
            }
            Some(LRESULT(1))
        }
        WM_ENDSESSION => {
            if wparam.0 != 0 {
                with_state(|s| s.emitter.post(Event::Quit));
            }
            Some(LRESULT(0))
        }
        _ => None,
    }));
    match r {
        Ok(Some(l)) => l,
        // SAFETY: DefWindowProcW with the arguments we were called with.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn is_foreground_family(hwnd: HWND) -> bool {
    // SAFETY: plain window-handle queries.
    unsafe {
        let fg = GetForegroundWindow();
        !fg.is_invalid() && (hwnd == fg || GetAncestor(hwnd, GA_ROOT) == GetAncestor(fg, GA_ROOT))
    }
}

unsafe extern "system" fn winevent_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    idobject: i32,
    idchild: i32,
    _thread: u32,
    _time: u32,
) {
    crate::win::perf::WINEVENTS.hit();
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let e = match event {
            EVENT_SYSTEM_FOREGROUND | EVENT_SYSTEM_DESKTOPSWITCH => Some(Event::Focus),
            EVENT_SYSTEM_MINIMIZESTART => Some(Event::Focus),
            EVENT_OBJECT_LOCATIONCHANGE if idobject == OBJID_CARET.0 => is_foreground_family(hwnd).then_some(Event::Changed),
            EVENT_OBJECT_LOCATIONCHANGE if idobject == OBJID_WINDOW.0 && idchild == CHILDID_SELF as i32 => {
                is_foreground_family(hwnd).then_some(Event::Moved)
            }
            EVENT_OBJECT_VALUECHANGE | EVENT_OBJECT_TEXTSELECTIONCHANGED if idobject == 0 || idobject == -4 || idobject == -8 => {
                is_foreground_family(hwnd).then_some(Event::Changed)
            }
            _ => None,
        };
        if let Some(e) = e {
            with_state(|s| s.emitter.post(e));
        }
    }));
}

fn register_class(name: &[u16], proc_: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT, inst: HINSTANCE) -> bool {
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(proc_),
        hInstance: inst,
        lpszClassName: PCWSTR(name.as_ptr()),
        ..Default::default()
    };
    // SAFETY: `wc` is fully initialised and `name` outlives the call (the system copies the class name).
    unsafe { RegisterClassExW(&wc) != 0 }
}

fn run(
    emitter: Emitter,
    diag: Diag,
    queue: Arc<Mutex<Queue>>,
    thread_id: Arc<AtomicU32>,
    hwnd_out: Arc<std::sync::atomic::AtomicIsize>,
    ready: Sender<Result<(), String>>,
) {
    // SAFETY: the calls below are Win32 window and hook set-up on this thread, with pointers to locals that outlive each call.
    unsafe {
        let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        thread_id.store(GetCurrentThreadId(), Ordering::SeqCst);
        let inst: HINSTANCE = GetModuleHandleW(PCWSTR::null()).map(|m| m.into()).unwrap_or_default();
        let (cls_msg, cls_sess) = (wide("GraylingHubMessage"), wide("GraylingHubSession"));
        register_class(&cls_msg, msg_proc, inst);
        register_class(&cls_sess, session_proc, inst);
        let msg_hwnd = match CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(cls_msg.as_ptr()),
            PCWSTR::null(),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(inst),
            None,
        ) {
            Ok(h) => h,
            Err(e) => {
                let _ = ready.send(Err(format!("the message window could not be made: {}", hr(&e))));
                return;
            }
        };
        // A hidden top-level window: message-only windows are not sent broadcasts, and the power notices are one.
        let sess_hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(cls_sess.as_ptr()),
            PCWSTR::null(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(inst),
            None,
        )
        .ok();
        let mut power: Option<HPOWERNOTIFY> = None;
        let mut wts = false;
        if let Some(h) = sess_hwnd {
            wts = WTSRegisterSessionNotification(h, NOTIFY_FOR_THIS_SESSION).is_ok();
            power = RegisterSuspendResumeNotification(h.into(), DEVICE_NOTIFY_WINDOW_HANDLE).ok();
            if !wts {
                diag.fact("session notifications not registered");
            }
        } else {
            diag.fact("session window not made");
        }
        let hooks: Vec<HWINEVENTHOOK> = [
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZESTART),
            (EVENT_SYSTEM_DESKTOPSWITCH, EVENT_SYSTEM_DESKTOPSWITCH),
            (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE),
            (EVENT_OBJECT_VALUECHANGE, EVENT_OBJECT_VALUECHANGE),
            (EVENT_OBJECT_TEXTSELECTIONCHANGED, EVENT_OBJECT_TEXTSELECTIONCHANGED),
        ]
        .into_iter()
        .map(|(a, b)| SetWinEventHook(a, b, None, Some(winevent_proc), 0, 0, WINEVENT_OUTOFCONTEXT))
        .filter(|h| !h.is_invalid())
        .collect();
        diag.fact(&format!("winevent hooks={} of 6", hooks.len()));

        STATE.with(|s| {
            *s.borrow_mut() = Some(State {
                emitter: emitter.clone(),
                diag: diag.clone(),
                queue,
                desired: Vec::new(),
                registered: Vec::new(),
                improve: None,
                improve_held: None,
                suspended: false,
                passing: None,
                flush_timer: false,
                msg_hwnd,
            })
        });
        hwnd_out.store(msg_hwnd.0 as isize, Ordering::SeqCst);
        emitter.set_hub(msg_hwnd.0 as isize);
        let _ = ready.send(Ok(()));

        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }

        // Release everything on the thread that holds it.
        emitter.set_hub(0);
        hwnd_out.store(0, Ordering::SeqCst);
        with_state(|s| {
            s.desired.clear();
            s.suspended = false;
            s.passing = None;
            s.reconcile();
        });
        for h in hooks {
            let _ = UnhookWinEvent(h);
        }
        if let Some(p) = power {
            let _ = UnregisterSuspendResumeNotification(p);
        }
        if let Some(h) = sess_hwnd {
            if wts {
                let _ = WTSUnRegisterSessionNotification(h);
            }
            let _ = DestroyWindow(h);
        }
        let _ = DestroyWindow(msg_hwnd);
        STATE.with(|s| *s.borrow_mut() = None);
    }
    let _ = Instant::now();
}
