//! Which font a name is on this Mac, for the grey text: the fonts the app carries (registered for this process), a font by the name a program
//! gives or by its family with bold and italic, the height of its line and the width of a text in it. All of it is also asked from the
//! Accessibility thread (a font is a plain, immutable object; sizing a short text needs no window), not only the main thread.

use objc2::AnyThread;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::NSAttributedStringNSStringDrawing;
use objc2_app_kit::{
    NSFont, NSFontAttributeName, NSFontDescriptor, NSFontDescriptorAttributeName, NSFontDescriptorSymbolicTraits, NSFontFamilyAttribute,
};
use objc2_foundation::{NSAttributedString, NSDictionary, NSString, NSURL};
use std::ffi::c_void;
use std::path::Path;

#[link(name = "CoreText", kind = "framework")]
unsafe extern "C" {
    /// `kCTFontManagerScopeProcess` is 1: the font is there for this process only, until it ends.
    fn CTFontManagerRegisterFontsForURL(font_url: *const c_void, scope: u32, error: *mut *mut c_void) -> bool;
}

const SCOPE_PROCESS: u32 = 1;

/// Makes the font files in `dir` (`.ttf`, `.otf`, `.ttc`) available to this process, so that [`resolve`] finds them by name, and says how many
/// were taken. Nothing is installed for the person: the fonts go away with the process.
pub fn register_fonts(dir: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    let mut n = 0;
    for e in entries.flatten() {
        let path = e.path();
        let ext = path.extension().and_then(|x| x.to_str()).unwrap_or("").to_ascii_lowercase();
        if !matches!(ext.as_str(), "ttf" | "otf" | "ttc") {
            continue;
        }
        let Some(p) = path.to_str() else { continue };
        let url = NSURL::fileURLWithPath_isDirectory(&NSString::from_str(p), false);
        let url_ptr: *const NSURL = &*url;
        // SAFETY: an NSURL is a CFURL (toll-free bridged), which is what the call takes; the error slot is null, so no error object is made.
        if unsafe { CTFontManagerRegisterFontsForURL(url_ptr.cast(), SCOPE_PROCESS, std::ptr::null_mut()) } {
            n += 1;
        }
    }
    n
}

/// A name for comparing: lower case without spaces, dashes and underscores ("Slack-Lato" and "slack lato" are one).
fn plain(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Whether `f` is the font asked for by `name` (a family, a PostScript name or a full name), and not what the system gives for a name it does
/// not know.
fn is_it(f: &NSFont, name: &str) -> bool {
    let want = plain(name);
    let family = f.familyName().map(|n| plain(&n.to_string())).unwrap_or_default();
    let full = plain(&f.fontName().to_string());
    want == family || want == full || (!want.is_empty() && full.starts_with(&want) && family.starts_with(&want))
}

fn by_name(name: &str, size: f64) -> Option<Retained<NSFont>> {
    NSFont::fontWithName_size(&NSString::from_str(name), size).filter(|f| is_it(f, name))
}

/// The family `family` at `size`, bold and italic as asked, where the family has them (one that has not gives its regular face).
fn by_family(family: &str, size: f64, bold: bool, italic: bool) -> Option<Retained<NSFont>> {
    let key: &NSFontDescriptorAttributeName = unsafe { NSFontFamilyAttribute };
    let value = NSString::from_str(family);
    let value_obj: &AnyObject = &value;
    let attrs: Retained<NSDictionary<NSFontDescriptorAttributeName, AnyObject>> = NSDictionary::from_slices(&[key], &[value_obj]);
    // SAFETY: the dictionary holds an attribute name and its value, which is what the call takes.
    let mut d = unsafe { NSFontDescriptor::fontDescriptorWithFontAttributes(Some(&attrs)) };
    let mut traits = NSFontDescriptorSymbolicTraits(0);
    if bold {
        traits |= NSFontDescriptorSymbolicTraits::TraitBold;
    }
    if italic {
        traits |= NSFontDescriptorSymbolicTraits::TraitItalic;
    }
    if traits.0 != 0 {
        d = d.fontDescriptorWithSymbolicTraits(traits);
    }
    NSFont::fontWithDescriptor_size(&d, size).filter(|f| is_it(f, family))
}

/// The first of `names` (families or PostScript names, best first) that is a font on this Mac, at `size`, bold and italic as asked; `None` when
/// none is. Without bold or italic a PostScript name is tried first; with them the family, so that "Lato" bold is Lato Bold.
pub fn resolve(names: &[String], size: f64, bold: bool, italic: bool) -> Option<Retained<NSFont>> {
    let size = size.max(1.0);
    names.iter().find_map(|n| {
        if bold || italic {
            by_family(n, size, bold, italic).or_else(|| by_name(n, size))
        } else {
            by_name(n, size).or_else(|| by_family(n, size, false, false))
        }
    })
}

/// The system's interface font at `size`, bold and italic as asked.
pub fn system(size: f64, bold: bool, italic: bool) -> Retained<NSFont> {
    let size = size.max(1.0);
    let base = if bold { NSFont::boldSystemFontOfSize(size) } else { NSFont::systemFontOfSize(size) };
    if !italic {
        return base;
    }
    let d = base.fontDescriptor();
    let traits = d.symbolicTraits() | NSFontDescriptorSymbolicTraits::TraitItalic;
    NSFont::fontWithDescriptor_size(&d.fontDescriptorWithSymbolicTraits(traits), size).unwrap_or(base)
}

/// The font for the grey text: the first of `names` that exists, else the system's.
pub fn resolve_or_system(names: &[String], size: f64, bold: bool, italic: bool) -> Retained<NSFont> {
    resolve(names, size, bold, italic).unwrap_or_else(|| system(size, bold, italic))
}

/// The height of a line of text in `f`, ascent plus descent (what a program's rectangle of a character is, give or take rounding).
pub fn line_height(f: &NSFont) -> f64 {
    f.ascender() - f.descender()
}

/// The width of `text` set in `f`, in points.
pub fn text_width(f: &NSFont, text: &str) -> f64 {
    if text.is_empty() {
        return 0.0;
    }
    let font_obj: &AnyObject = f;
    // SAFETY: the key is AppKit's font attribute name and the value an NSFont, which is what it holds.
    let dict: Retained<NSDictionary<objc2_foundation::NSAttributedStringKey, AnyObject>> =
        unsafe { NSDictionary::from_slices(&[NSFontAttributeName], &[font_obj]) };
    let s = unsafe { NSAttributedString::initWithString_attributes(NSAttributedString::alloc(), &NSString::from_str(text), Some(&dict)) };
    s.size().width
}

/// The fonts tried when a program names none (its text on the caret's line is compared with each, where it exists on this Mac): the system's
/// own is the reference.
pub const TRIED: &[&str] = &["Helvetica Neue", "Arial", "Georgia", "Times New Roman", "Verdana", "Menlo", "Courier New", "Lato", "Inter"];
