//! Which font the grey text is drawn in. A program says a family; DirectWrite given a family the system does not have draws some other font,
//! and a page's web font (Slack's "Slack-Lato") is one only that page has. So the families to try come from `grayling_app::fonts::candidates`
//! (what the program says, the font a known web font is, the font a known program uses), and the first that exists wins: in the system's fonts,
//! or among the fonts the app carries (loaded from a folder into a private collection of their own). When none exists, Segoe UI.

use crate::layout;
use crate::win::com::wide;
use grayling_app::fonts::{self, BUNDLED};
use grayling_app::system::{App, Font};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWriteCreateFactory, IDWriteFactory, IDWriteFactory5, IDWriteFontCollection,
};
use windows::core::{BOOL, Interface, PCWSTR};

/// What is drawn when no family the program names exists.
pub const FALLBACK: &str = "Segoe UI";

/// The folder of the fonts the app carries (`fonts/` in its resources), set once by [`use_fonts`].
static DIR: OnceLock<PathBuf> = OnceLock::new();

/// Tells where the fonts the app carries are (`Lato-Regular.ttf`, … as `grayling_app::fonts::BUNDLED` lists them). Call it before the system
/// starts; without it only the system's fonts are used.
pub fn use_fonts(dir: &Path) {
    let _ = DIR.set(dir.to_path_buf());
}

/// A family to draw in, and how.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Face {
    pub family: String,
    /// The family is one the app carries, not the system's: it is asked for in the app's own collection.
    pub bundled: bool,
    pub bold: bool,
    pub italic: bool,
}

impl Face {
    /// Segoe UI, as the chip and the fallback draw.
    pub fn segoe() -> Face {
        Face { family: FALLBACK.into(), ..Face::default() }
    }

    /// A family named as it is (a classic control's: the family GDI made its font in).
    pub fn named(family: &str) -> Face {
        Face { family: family.into(), ..Face::default() }
    }
}

/// Where a face came from, for the facts.
#[derive(Debug, Clone, PartialEq)]
pub struct Resolved {
    pub face: Face,
    /// "the system's", "carried by the app" or "none of the names exists".
    pub from: &'static str,
    /// A family was found (the face is not the fallback).
    pub found: bool,
}

/// DirectWrite's factory (the shared one: one for the process), the system's fonts and, once [`use_fonts`] was called, the app's.
pub struct Fonts {
    pub dw: IDWriteFactory,
    system: Option<IDWriteFontCollection>,
    bundled: OnceLock<(Option<IDWriteFontCollection>, String)>,
    known: Mutex<HashMap<String, Resolved>>,
}

// SAFETY: DirectWrite's factory and its font collections are free-threaded: they are immutable once made and every call on them is
// thread-safe (the documentation says so for IDWriteFactory and IDWriteFontCollection).
unsafe impl Send for Fonts {}
unsafe impl Sync for Fonts {}

static SHARED: OnceLock<Option<Fonts>> = OnceLock::new();

/// The fonts of the process; `None` when DirectWrite is not there.
pub fn shared() -> Option<&'static Fonts> {
    SHARED.get_or_init(Fonts::new).as_ref()
}

fn has(col: &IDWriteFontCollection, name: &str) -> bool {
    let n = wide(name);
    let (mut index, mut exists) = (0u32, BOOL(0));
    // SAFETY: COM call with a NUL-terminated name and two out values that live through it.
    unsafe { col.FindFamilyName(PCWSTR(n.as_ptr()), &mut index, &mut exists).is_ok() && exists.as_bool() }
}

impl Fonts {
    fn new() -> Option<Fonts> {
        // SAFETY: COM calls creating the shared factory and asking it for the system's fonts.
        unsafe {
            let dw = DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED).ok()?;
            let mut system = None;
            let _ = dw.GetSystemFontCollection(&mut system as *mut _, false);
            Some(Fonts { dw, system, bundled: OnceLock::new(), known: Mutex::new(HashMap::new()) })
        }
    }

    /// The app's fonts as a collection of their own (made at the first need after [`use_fonts`]), and what happened in a line for the facts.
    fn bundled(&self) -> Option<&(Option<IDWriteFontCollection>, String)> {
        let dir = DIR.get()?;
        Some(self.bundled.get_or_init(|| match self.load(dir) {
            Ok((c, families)) => (Some(c), format!("fonts carried by the app: {families} families from {}", dir.display())),
            Err(e) => (None, format!("fonts carried by the app not loaded from {}: {e}", dir.display())),
        }))
    }

    /// The collection of the fonts the app carries, for `CreateTextFormat`.
    pub fn bundled_collection(&self) -> Option<&IDWriteFontCollection> {
        self.bundled().and_then(|(c, _)| c.as_ref())
    }

    /// What happened loading the app's fonts (once), for the facts.
    pub fn bundled_note(&self) -> Option<&str> {
        self.bundled().map(|(_, n)| n.as_str())
    }

    fn load(&self, dir: &Path) -> Result<(IDWriteFontCollection, u32), String> {
        let e = |what: &str, e: windows::core::Error| format!("{what}: {:#010x}", e.code().0);
        // SAFETY: COM calls; the paths are NUL-terminated and live through the calls, and the font files stay where they are.
        unsafe {
            let f5: IDWriteFactory5 = self.dw.cast().map_err(|x| e("DirectWrite 1703 or later is needed", x))?;
            let builder = f5.CreateFontSetBuilder().map_err(|x| e("font set builder", x))?;
            for (_, files) in BUNDLED {
                for file in *files {
                    let path = wide(&dir.join(file).to_string_lossy());
                    let ff = self.dw.CreateFontFileReference(PCWSTR(path.as_ptr()), None).map_err(|x| e(file, x))?;
                    builder.AddFontFile(&ff).map_err(|x| e(file, x))?;
                }
            }
            let set = builder.CreateFontSet().map_err(|x| e("font set", x))?;
            let col = f5.CreateFontCollectionFromFontSet(&set).map_err(|x| e("font collection", x))?;
            let families = col.GetFontFamilyCount();
            Ok((col.cast::<IDWriteFontCollection>().map_err(|x| e("font collection", x))?, families))
        }
    }

    /// The height of a line of `face` at `px`, as DirectWrite lays it (ascent + descent): what the zoom of a page is measured against.
    pub fn line_height(&self, face: &Face, px: f64) -> Option<f64> {
        use windows::Win32::Graphics::DirectWrite::{
            DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_ITALIC, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_BOLD,
            DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_METRICS,
        };
        let fam = wide(&face.family);
        let own = if face.bundled { self.bundled_collection() } else { None };
        // SAFETY: COM calls on the factory with a NUL-terminated name and a text that outlive them.
        unsafe {
            let fmt = self
                .dw
                .CreateTextFormat(
                    PCWSTR(fam.as_ptr()),
                    own,
                    if face.bold { DWRITE_FONT_WEIGHT_BOLD } else { DWRITE_FONT_WEIGHT_NORMAL },
                    if face.italic { DWRITE_FONT_STYLE_ITALIC } else { DWRITE_FONT_STYLE_NORMAL },
                    DWRITE_FONT_STRETCH_NORMAL,
                    px as f32,
                    windows::core::w!("en-us"),
                )
                .ok()?;
            let layout = self.dw.CreateTextLayout(&[b'x' as u16], &fmt, 1000.0, (px * 4.0) as f32).ok()?;
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m).ok()?;
            Some(f64::from(m.height)).filter(|h| *h > 0.0)
        }
    }

    /// The width of `text` on one line in `face` at `px`, as DirectWrite lays it (the space at its end counts).
    pub fn width_of(&self, face: &Face, px: f64, text: &str) -> Option<f64> {
        use windows::Win32::Graphics::DirectWrite::{
            DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_ITALIC, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_BOLD,
            DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_METRICS, DWRITE_WORD_WRAPPING_NO_WRAP,
        };
        let fam = wide(&face.family);
        let own = if face.bundled { self.bundled_collection() } else { None };
        let u: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: COM calls on the factory with a NUL-terminated name and a text that outlive them.
        unsafe {
            let fmt = self
                .dw
                .CreateTextFormat(
                    PCWSTR(fam.as_ptr()),
                    own,
                    if face.bold { DWRITE_FONT_WEIGHT_BOLD } else { DWRITE_FONT_WEIGHT_NORMAL },
                    if face.italic { DWRITE_FONT_STYLE_ITALIC } else { DWRITE_FONT_STYLE_NORMAL },
                    DWRITE_FONT_STRETCH_NORMAL,
                    px as f32,
                    windows::core::w!("en-us"),
                )
                .ok()?;
            let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            let layout = self.dw.CreateTextLayout(&u, &fmt, 100_000.0, (px * 4.0) as f32).ok()?;
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m).ok()?;
            Some(f64::from(m.widthIncludingTrailingWhitespace.max(m.width)))
        }
    }

    /// The font of a page's web font that has no name here, chosen by the width of `pieces` (what stands on the caret's line and the lines before it:
    /// each stretch's text and the width the program gives it) at `font`'s size against the program's width in all, `grayling_app::fonts::choose_by_width`: the name of
    /// a family that exists, or `None` (Segoe UI). The page's zoom is not in the size the program says (Chromium), so each font is measured at the zoom
    /// its height says (`char_h`, the height of the program's characters; `layout::snap_zoom`), and a font whose height fits at no zoom is left out.
    pub fn guess(&self, font: &Font, pieces: &[(String, f64)], char_h: f64, dpi: u32) -> (Option<String>, String) {
        let Some(px) = font.size else { return (None, "no size".into()) };
        let program_w: f64 = pieces.iter().map(|p| p.1).sum();
        let chars: usize = pieces.iter().map(|p| p.0.chars().count()).sum();
        let widths: Vec<(&str, f64)> = layout::GUESS_FONTS
            .iter()
            .filter(|n| **n != "Segoe UI")
            .filter_map(|name| {
                let bundled = self.find(name)?;
                let face = Face { family: (*name).into(), bundled, bold: font.bold, italic: font.italic };
                let zoom = layout::snap_zoom(char_h / self.line_height(&face, px)?)?;
                let w = pieces.iter().map(|p| self.width_of(&face, px * zoom, &p.0)).sum::<Option<f64>>()?;
                Some((*name, w))
            })
            .collect();
        let slack = layout::size_slack(px, dpi);
        // Segoe UI is the system's font, the one the fonts must beat.
        let segoe = {
            let face = Face::segoe();
            layout::snap_zoom(char_h / self.line_height(&face, px).unwrap_or(f64::NAN))
                .and_then(|zoom| pieces.iter().map(|p| self.width_of(&face, px * zoom, &p.0)).sum::<Option<f64>>())
                .unwrap_or(f64::NAN)
        };
        let noise = grayling_app::fonts::fit_noise(pieces.len(), program_w, grayling_app::fonts::NOISE_PX_WINDOWS);
        let chosen = grayling_app::fonts::choose_by_width(
            program_w,
            chars,
            pieces.len(),
            slack,
            grayling_app::fonts::NOISE_PX_WINDOWS,
            segoe,
            &widths,
        )
        .map(str::to_string);
        // What was measured, for the facts (never the text): the width the program gives and how far each font is from it.
        let near: Vec<String> = widths.iter().map(|(n, w)| format!("{n} {:+.1}%", (w / program_w - 1.0) * 100.0)).collect();
        let note = format!(
            "{chars} chars on {} lines, program width {program_w:.1} px, character {char_h:.0} px, size {px:.2} px, slack {:.1}%, noise {:.1}%: Segoe UI {:+.1}%, {}; chosen {}",
            pieces.len(),
            slack * 100.0,
            noise * 100.0,
            (segoe / program_w - 1.0) * 100.0,
            near.join(", "),
            chosen.as_deref().unwrap_or("none")
        );
        (chosen, note)
    }

    /// Whether the system has the family, or the app carries it: `Some(false)` the system's, `Some(true)` the app's (the system's wins when both have it).
    fn find(&self, family: &str) -> Option<bool> {
        if self.system.as_ref().is_some_and(|s| has(s, family)) {
            return Some(false);
        }
        self.bundled_collection().filter(|b| has(b, family)).map(|_| true)
    }

    /// The face for the grey text of a box of `app` (in a window titled `title`: a web app is found by it, and only compared, never kept) whose
    /// font is `font`: the first family of [`fonts::candidates`] that exists, else Segoe UI; bold and italic as the program says.
    pub fn resolve(&self, font: Option<&Font>, app: &App, title: &str) -> Resolved {
        let reported = font.and_then(|f| f.family.as_deref());
        let key = format!("{reported:?}|{:?}|{:?}|{:?}", app.exe, app.name, fonts::web_app_font(title));
        let mut r = {
            let mut known = self.known.lock().unwrap_or_else(|p| p.into_inner());
            if known.len() > 64 {
                known.clear();
            }
            known
                .entry(key)
                .or_insert_with(|| {
                    fonts::candidates(reported, app, title)
                        .into_iter()
                        .find_map(|name| {
                            self.find(&name).map(|bundled| Resolved {
                                face: Face { family: name, bundled, ..Face::default() },
                                from: if bundled { "carried by the app" } else { "the system's" },
                                found: true,
                            })
                        })
                        .unwrap_or(Resolved { face: Face::segoe(), from: "none of the names exists", found: false })
                })
                .clone()
        };
        r.face.bold = font.is_some_and(|f| f.bold);
        r.face.italic = font.is_some_and(|f| f.italic);
        r
    }
}
