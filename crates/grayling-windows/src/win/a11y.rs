//! What Windows says about assistive technology (docs/accessibility.md), and speaking to it.
//!
//! * **A screen reader runs**: `SPI_GETSCREENREADER` (NVDA, JAWS and others tell Windows with `SPI_SETSCREENREADER`), or Narrator's
//!   `RunningState` (`HKCU\Software\Microsoft\Narrator\NoRoam`, a DWORD that is 1 while Narrator runs). Both are cheap reads, made on the
//!   loop's own thread at each focus change and every 2 s.
//! * **A contrast theme** (`SPI_GETHIGHCONTRAST`, `HCF_HIGHCONTRASTON`): the overlay draws in the system's colours (`GetSysColor`).
//! * **Animations off** (`SPI_GETCLIENTAREAANIMATION`): nothing in the overlay fades or slides in any case (its windows are put on the
//!   screen with `UpdateLayeredWindow`); the flag is read so that the harness can say it saw it.
//! * **Speaking**: `UiaRaiseNotificationEvent` on the host provider of one of the overlay's windows, `NotificationKind_ActionCompleted`
//!   with `NotificationProcessing_ImportantMostRecent`, which Narrator and NVDA say after what they are saying.

use crate::win::com::wide;
use std::ffi::c_void;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{COLOR_HOTLIGHT, COLOR_WINDOW, COLOR_WINDOWTEXT, GetSysColor, SYS_COLOR_INDEX};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::Accessibility::{
    HCF_HIGHCONTRASTON, HIGHCONTRASTW, NotificationKind_ActionCompleted, NotificationProcessing_ImportantMostRecent,
    UiaHostProviderFromHwnd, UiaRaiseNotificationEvent,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST, SPI_GETSCREENREADER, SYSTEM_PARAMETERS_INFO_ACTION,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::{BSTR, PCWSTR};

/// A boolean `SystemParametersInfo` value.
fn spi_bool(action: SYSTEM_PARAMETERS_INFO_ACTION) -> Option<bool> {
    let mut v: i32 = 0;
    // SAFETY: the SPI_GET… actions that write a BOOL take a pointer to four bytes, which `v` is, for the call only.
    unsafe { SystemParametersInfoW(action, 0, Some(&mut v as *mut i32 as *mut c_void), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) }
        .ok()
        .map(|()| v != 0)
}

/// Narrator's own sign: `RunningState` is 1 while it runs.
fn narrator_running() -> bool {
    let mut v = 0u32;
    let mut n = 4u32;
    let key = wide(r"Software\Microsoft\Narrator\NoRoam");
    let name = wide("RunningState");
    // SAFETY: RegGetValueW with NUL-terminated names and a 4-byte buffer for a DWORD.
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut v as *mut u32 as *mut c_void),
            Some(&mut n),
        )
    };
    r.0 == 0 && v == 1
}

/// Whether a screen reader runs: one told Windows so, or Narrator runs.
pub fn screen_reader() -> bool {
    spi_bool(SPI_GETSCREENREADER).unwrap_or(false) || narrator_running()
}

/// What the person's accessibility settings ask of the overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Look {
    /// A contrast theme is on.
    pub contrast_theme: bool,
    /// Animations are off (the overlay has none: this only says what was seen).
    pub animations_off: bool,
}

impl Look {
    pub fn now() -> Look {
        let mut hc = HIGHCONTRASTW { cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
        // SAFETY: SPI_GETHIGHCONTRAST fills a HIGHCONTRASTW whose size is given; the scheme name is not asked for (a null pointer).
        let ok = unsafe {
            SystemParametersInfoW(
                SPI_GETHIGHCONTRAST,
                hc.cbSize,
                Some(&mut hc as *mut HIGHCONTRASTW as *mut c_void),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        }
        .is_ok();
        Look {
            contrast_theme: ok && hc.dwFlags.contains(HCF_HIGHCONTRASTON),
            animations_off: spi_bool(SPI_GETCLIENTAREAANIMATION) == Some(false),
        }
    }
}

/// A system colour as red, green, blue.
pub fn sys_color(index: SYS_COLOR_INDEX) -> [u8; 3] {
    // SAFETY: GetSysColor takes an index and returns a COLORREF (0x00BBGGRR).
    let c = unsafe { GetSysColor(index) };
    [(c & 0xff) as u8, ((c >> 8) & 0xff) as u8, ((c >> 16) & 0xff) as u8]
}

/// The colours of a contrast theme: the window, its text, and the colour of links (for what is marked).
pub struct Theme {
    pub window: [u8; 3],
    pub text: [u8; 3],
    pub accent: [u8; 3],
}

impl Theme {
    pub fn now() -> Theme {
        Theme { window: sys_color(COLOR_WINDOW), text: sys_color(COLOR_WINDOWTEXT), accent: sys_color(COLOR_HOTLIGHT) }
    }
}

/// Has the screen reader say `text` after what it is saying, as a UI Automation notification of the window `hwnd` (any thread; the
/// window's own thread is the one that should call it).
pub fn raise(hwnd: HWND, text: &str) -> Result<(), String> {
    let (words, id) = (BSTR::from(text), BSTR::from("grayling-suggestion"));
    // SAFETY: UiaHostProviderFromHwnd takes our window handle and returns a provider we own; UiaRaiseNotificationEvent borrows it and two
    // BSTRs that outlive the call.
    unsafe {
        let provider = UiaHostProviderFromHwnd(hwnd).map_err(|e| format!("host provider: {e}"))?;
        UiaRaiseNotificationEvent(&provider, NotificationKind_ActionCompleted, NotificationProcessing_ImportantMostRecent, &words, &id)
            .map_err(|e| format!("notification: {e}"))
    }
}
