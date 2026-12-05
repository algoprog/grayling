//! The overlay: the grey text, the chips and the underlines, drawn in borderless panels that never take the focus. All of it runs on the
//! main thread (AppKit's); the system hands it a plain [`DrawSpec`] with [`draw`] and [`hide`].
//!
//! * **One panel for the grey text**, one for the chip (a suggestion inside a text, or a word typed wrong with `Tab: …`), one for the
//!   underlines. Each is made once and then updated in place (frame and contents), so that nothing flickers when only the text gets shorter
//!   as letters of it are typed; `orderFrontRegardless` is called only when a panel was hidden.
//! * **Level** `NSModalPanelWindowLevel` (8): above normal and floating windows, below the menu bar (24) and system menus. Collection
//!   behaviour `canJoinAllSpaces | stationary | fullScreenAuxiliary | ignoresCycle`, mouse events ignored, not in the Window menu, hidden
//!   from accessibility (VoiceOver does not read the grey text twice), sharing type left at its default (a screen recording shows them).
//! * **Coordinates** come in as Accessibility's (points, origin top left of the main screen) and are flipped here ([`crate::logic::to_appkit`]).
//! * **Look.** The grey text is the program's font (name and size, else the system font at 0.75 of the caret's height), in the program's text
//!   colour at the opacity given (next word dimmer), its baseline on the caret line's, cut at the box's right edge (right-to-left text
//!   goes to the left of the caret). The chip uses dynamic system colours, so it is light or dark as the effective appearance is.
//!
//! * **Increase contrast and Reduce motion** (`NSWorkspace`, read at each draw: docs/accessibility.md). With Increase contrast the grey text is
//!   drawn at no less than 0.85 ([`crate::logic::grey_strength`]) and the chips in the system's own colours (window background, label) with a
//!   full 1 pt border. With Reduce motion the panels' own animation is off (`NSWindowAnimationBehaviorNone`), so nothing fades or slides in.
//!
//! Nothing here logs text.

use crate::logic;
use grayling_app::system::{App, Font, Rect};
use grayling_typing::logic::diff_letters;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AllocAnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSAccessibility, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSAttributedStringNSStringDrawing,
    NSBackingStoreType, NSBezierPath, NSColor, NSFont, NSFontAttributeName, NSForegroundColorAttributeName, NSGraphicsContext, NSPanel,
    NSScreen, NSView, NSWindowAnimationBehavior, NSWindowCollectionBehavior, NSWindowStyleMask, NSWorkspace,
};
use objc2_foundation::{NSArray, NSAttributedString, NSDictionary, NSPoint, NSRect, NSSize, NSString};
use std::cell::{Cell, RefCell};

/// The grey text to show.
#[derive(Debug, Clone, PartialEq)]
pub struct GreyDraw {
    pub word: String,
    pub next: String,
    /// A suggestion inside a text: drawn as a chip over the caret.
    pub mid: bool,
}

/// The chip of a word typed wrong.
#[derive(Debug, Clone, PartialEq)]
pub struct ChipDraw {
    pub typed: String,
    pub word: String,
    pub tab: bool,
}

/// The chip of a whole sentence: the sentence as it will be, in pieces (with whether each is a changed word), cut to a line.
#[derive(Debug, Clone, PartialEq)]
pub struct SentenceDraw {
    pub parts: Vec<(String, bool)>,
    /// A rewrite of Improve: no amber bar (nothing in it is a mistake).
    pub improve: bool,
}

/// The longest a sentence chip is, in characters (a line of the chip: a long sentence is shown around its changes).
pub const SENTENCE_CHIP_CHARS: usize = 90;

/// Everything the overlay draws, with every place resolved (Accessibility coordinates).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DrawSpec {
    pub grey: Option<GreyDraw>,
    pub chip: Option<ChipDraw>,
    /// A corrected sentence: its chip (nothing else shows with it).
    pub sentence: Option<SentenceDraw>,
    pub caret: Option<Rect>,
    pub bounds: Option<Rect>,
    pub font: Option<Font>,
    /// The program the box is in (a program that names no font may be known to draw with one).
    pub app: App,
    pub rtl: bool,
    pub size: f64,
    pub opacity: f64,
    /// The words typed wrong, one rectangle each (their first line).
    pub marks: Vec<Rect>,
    /// Where the typo chip goes (the rectangle of its word).
    pub chip_target: Option<Rect>,
    /// The letters of the word typed so far (the end of the text before the caret), for a suggestion shown as a chip: they are drawn, the
    /// rest of the word follows in grey.
    pub typed: String,
}

// ---- drawing view

#[derive(Clone)]
enum Paint {
    Fixed(f64, f64, f64, f64),
    Label(f64),
    Red(f64),
    /// The chip's colours (Hydor's): opaque ground, hairline, text at an opacity, the amber bar.
    ChipBg,
    ChipBorder,
    ChipText(f64),
    Amber,
}

#[derive(Clone)]
enum Op {
    /// Text is built when it is drawn: dynamic colours (`labelColor`…) then resolve under the view's own appearance, light or dark.
    Text {
        text: String,
        font: Retained<NSFont>,
        paint: Paint,
        at: (f64, f64),
    },
    RoundRect {
        r: (f64, f64, f64, f64),
        radius: f64,
        fill: Option<Paint>,
        stroke: Option<(Paint, f64)>,
    },
    /// The chip: opaque ground, hairline border, and (for a word typed wrong) a 3 pt amber bar at the left, clipped to the rounded shape.
    Chip {
        r: (f64, f64, f64, f64),
        radius: f64,
        bar: bool,
    },
    Line {
        from: (f64, f64),
        to: (f64, f64),
        paint: Paint,
        width: f64,
    },
}

/// How the system asks to be drawn for: the appearance, and Increase contrast.
#[derive(Clone, Copy, Default)]
struct Mode {
    dark: bool,
    high: bool,
}

/// What the person's accessibility settings ask of the overlay (read on the main thread).
#[derive(Clone, Copy, Default)]
struct Look {
    high_contrast: bool,
    reduce_motion: bool,
}

impl Look {
    fn now() -> Look {
        let ws = NSWorkspace::sharedWorkspace();
        Look { high_contrast: ws.accessibilityDisplayShouldIncreaseContrast(), reduce_motion: ws.accessibilityDisplayShouldReduceMotion() }
    }
}

fn color(p: &Paint, m: Mode) -> Retained<NSColor> {
    let dark = m.dark;
    if m.high {
        // Increase contrast: the system's own colours, never fainter than 0.85.
        match p {
            Paint::ChipBg => return NSColor::windowBackgroundColor(),
            Paint::ChipBorder => return NSColor::labelColor(),
            Paint::ChipText(a) => return NSColor::labelColor().colorWithAlphaComponent(logic::grey_strength(*a, true)),
            _ => {}
        }
    }
    let rgb = |r: f64, g: f64, b: f64, a: f64| NSColor::colorWithSRGBRed_green_blue_alpha(r / 255.0, g / 255.0, b / 255.0, a);
    match p {
        Paint::ChipBg => {
            if dark {
                rgb(28.0, 33.0, 40.0, 1.0)
            } else {
                rgb(255.0, 255.0, 255.0, 1.0)
            }
        }
        Paint::ChipBorder => {
            if dark {
                rgb(255.0, 255.0, 255.0, 0.16)
            } else {
                rgb(0.0, 0.0, 0.0, 0.14)
            }
        }
        Paint::ChipText(a) => {
            if dark {
                rgb(230.0, 237.0, 243.0, *a)
            } else {
                rgb(31.0, 35.0, 40.0, *a)
            }
        }
        Paint::Amber => rgb(240.0, 180.0, 41.0, 1.0),
        Paint::Fixed(r, g, b, a) => NSColor::colorWithSRGBRed_green_blue_alpha(*r, *g, *b, *a),
        Paint::Label(a) => NSColor::labelColor().colorWithAlphaComponent(*a),
        Paint::Red(a) => NSColor::systemRedColor().colorWithAlphaComponent(*a),
    }
}

#[derive(Default)]
struct Ivars {
    ops: RefCell<Vec<Op>>,
    /// Increase contrast was on when the ops were put.
    high: Cell<bool>,
}

define_class!(
    // SAFETY: NSView has no requirements on its subclasses; `drawRect:` is overridden with its documented signature.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "GraylingPaintView"]
    #[ivars = Ivars]
    struct PaintView;

    impl PaintView {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let m = Mode { dark: self.is_dark(), high: self.ivars().high.get() };
            for op in self.ivars().ops.borrow().iter() {
                match op {
                    Op::Text { text, font, paint, at } => {
                        attributed(text, font, paint, m).drawAtPoint(NSPoint::new(at.0, at.1));
                    }
                    Op::RoundRect { r, radius, fill, stroke } => {
                        let rect = NSRect::new(NSPoint::new(r.0, r.1), NSSize::new(r.2, r.3));
                        let path = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect, *radius, *radius);
                        if let Some(f) = fill {
                            color(f, m).setFill();
                            path.fill();
                        }
                        if let Some((c, w)) = stroke {
                            color(c, m).set();
                            path.setLineWidth(*w);
                            path.stroke();
                        }
                    }
                    Op::Chip { r, radius, bar } => {
                        let rect = NSRect::new(NSPoint::new(r.0, r.1), NSSize::new(r.2, r.3));
                        let path = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect, *radius, *radius);
                        color(&Paint::ChipBg, m).setFill();
                        path.fill();
                        if *bar {
                            NSGraphicsContext::saveGraphicsState_class();
                            path.addClip();
                            color(&Paint::Amber, m).setFill();
                            NSBezierPath::fillRect(NSRect::new(NSPoint::new(r.0, r.1), NSSize::new(3.0, r.3)));
                            NSGraphicsContext::restoreGraphicsState_class();
                        }
                        // The hairline, inside the edge (a full border with Increase contrast).
                        let inset = if m.high { 0.5 } else { 0.25 };
                        let inner =
                            NSRect::new(NSPoint::new(r.0 + inset, r.1 + inset), NSSize::new(r.2 - 2.0 * inset, r.3 - 2.0 * inset));
                        let line = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(inner, *radius, *radius);
                        color(&Paint::ChipBorder, m).set();
                        line.setLineWidth(if m.high { 1.0 } else { 0.5 });
                        line.stroke();
                    }
                    Op::Line { from, to, paint, width } => {
                        let path = NSBezierPath::bezierPath();
                        path.moveToPoint(NSPoint::new(from.0, from.1));
                        path.lineToPoint(NSPoint::new(to.0, to.1));
                        path.setLineWidth(*width);
                        color(paint, m).set();
                        path.stroke();
                    }
                }
            }
        }
    }
);

unsafe impl objc2::runtime::NSObjectProtocol for PaintView {}

impl PaintView {
    fn new(mtm: MainThreadMarker) -> Retained<PaintView> {
        let this = mtm.alloc::<PaintView>().set_ivars(Ivars::default());
        // SAFETY: `init` of the superclass on a freshly allocated, initialised-ivars object.
        unsafe { msg_send![super(this), init] }
    }

    /// Whether the view is drawn in a dark appearance.
    fn is_dark(&self) -> bool {
        let names = NSArray::from_slice(&[unsafe { NSAppearanceNameDarkAqua }, unsafe { NSAppearanceNameAqua }]);
        self.effectiveAppearance()
            .bestMatchFromAppearancesWithNames(&names)
            .is_some_and(|n| n.isEqualToString(unsafe { NSAppearanceNameDarkAqua }))
    }

    fn set_ops(&self, ops: Vec<Op>, high: bool) {
        *self.ivars().ops.borrow_mut() = ops;
        self.ivars().high.set(high);
        self.setNeedsDisplay(true);
    }
}

// ---- panels

struct PaintPanel {
    panel: Retained<NSPanel>,
    view: Retained<PaintView>,
    visible: bool,
}

impl PaintPanel {
    fn new(mtm: MainThreadMarker, shadow: bool) -> PaintPanel {
        let rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(10.0, 10.0));
        let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;
        // SAFETY: the designated initialiser of NSPanel, on an allocated panel.
        let panel: Retained<NSPanel> = unsafe {
            msg_send![mtm.alloc::<NSPanel>(), initWithContentRect: rect, styleMask: style, backing: NSBackingStoreType::Buffered, defer: false]
        };
        let view = PaintView::new(mtm);
        panel.setContentView(Some(&view));
        panel.setOpaque(false);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setHasShadow(shadow);
        panel.setIgnoresMouseEvents(true);
        panel.setHidesOnDeactivate(false);
        panel.setCanHide(false);
        panel.setFloatingPanel(true);
        panel.setExcludedFromWindowsMenu(true);
        // SAFETY: a plain flag; the window lives as long as we hold it.
        unsafe { panel.setReleasedWhenClosed(false) };
        panel.setLevel(8);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        // VoiceOver: neither the panel nor its view is an accessibility element.
        panel.setAccessibilityElement(false);
        view.setAccessibilityElement(false);
        PaintPanel { panel, view, visible: false }
    }

    /// Puts the panel at `frame` (AppKit coordinates) with `ops`, in place; shows it if it was hidden.
    fn put(&mut self, frame: NSRect, ops: Vec<Op>, look: Look) {
        self.view.set_ops(ops, look.high_contrast);
        // Reduce motion: the panel does not fade or slide in.
        self.panel.setAnimationBehavior(if look.reduce_motion {
            NSWindowAnimationBehavior::None
        } else {
            NSWindowAnimationBehavior::Default
        });
        self.panel.setFrame_display(frame, true);
        if !self.visible || !self.panel.isVisible() {
            self.panel.orderFrontRegardless();
            self.visible = true;
        }
        self.panel.invalidateShadow();
    }

    fn hide(&mut self) {
        if self.visible {
            self.panel.orderOut(None);
            self.visible = false;
        }
    }
}

/// The three panels.
pub struct Overlay {
    mtm: MainThreadMarker,
    /// What Increase contrast and Reduce motion say, as of the last draw.
    look: Look,
    grey: PaintPanel,
    chip: PaintPanel,
    marks: PaintPanel,
}

thread_local! {
    /// Main thread only.
    static OVERLAY: RefCell<Option<Overlay>> = const { RefCell::new(None) };
}

/// Draws `spec` (main thread); makes the panels on first use.
pub fn draw(mtm: MainThreadMarker, spec: &DrawSpec) {
    OVERLAY.with(|o| {
        let mut o = o.borrow_mut();
        let ov = o.get_or_insert_with(|| Overlay {
            mtm,
            look: Look::default(),
            grey: PaintPanel::new(mtm, false),
            chip: PaintPanel::new(mtm, true),
            marks: PaintPanel::new(mtm, false),
        });
        ov.look = Look::now();
        ov.draw(spec);
    });
}

/// Hides everything (main thread).
pub fn hide() {
    OVERLAY.with(|o| {
        if let Some(ov) = o.borrow_mut().as_mut() {
            ov.grey.hide();
            ov.chip.hide();
            ov.marks.hide();
        }
    });
}

/// Takes the panels away for good (main thread).
pub fn close() {
    OVERLAY.with(|o| {
        if let Some(mut ov) = o.borrow_mut().take() {
            for p in [&mut ov.grey, &mut ov.chip, &mut ov.marks] {
                p.hide();
                p.panel.close();
            }
        }
    });
}

// ---- layout

/// The visible frames of all screens (without the menu bar and the Dock), in Accessibility's coordinates: points, origin at the top left of the main
/// screen, as the rectangles of the boxes and the caret are (main thread).
pub fn visible_frames(mtm: MainThreadMarker) -> Vec<Rect> {
    let ph = primary_height(mtm);
    NSScreen::screens(mtm)
        .iter()
        .map(|s| {
            let f = s.visibleFrame();
            logic::from_appkit(Rect::new(f.origin.x, f.origin.y, f.size.width, f.size.height), ph)
        })
        .collect()
}

fn primary_height(mtm: MainThreadMarker) -> f64 {
    NSScreen::screens(mtm).iter().next().map_or(1_000.0, |s| s.frame().size.height)
}

/// The frame of the screen that holds the point (AppKit coordinates), else the main screen's.
fn screen_frame_at(mtm: MainThreadMarker, x: f64, y: f64) -> NSRect {
    let screens = NSScreen::screens(mtm);
    for s in screens.iter() {
        let f = s.frame();
        if x >= f.origin.x && x <= f.origin.x + f.size.width && y >= f.origin.y && y <= f.origin.y + f.size.height {
            return f;
        }
    }
    screens.iter().next().map_or(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1_600.0, 1_000.0)), |s| s.frame())
}

fn ns_rect(r: Rect) -> NSRect {
    NSRect::new(NSPoint::new(r.x, r.y), NSSize::new(r.w, r.h))
}

/// The font for the grey text: the one the program names, or the one it is known to draw with, bold and italic as it says; the system's own
/// when none of them is on this Mac.
fn font_for(f: &Option<Font>, app: &App, size: f64) -> Retained<NSFont> {
    let (bold, italic) = f.as_ref().map_or((false, false), |f| (f.bold, f.italic));
    let names = grayling_app::fonts::candidates(f.as_ref().and_then(|f| f.family.as_deref()), app, "");
    super::face::resolve_or_system(&names, size, bold, italic)
}

fn attributed(text: &str, font: &NSFont, paint: &Paint, m: Mode) -> Retained<NSAttributedString> {
    let col = color(paint, m);
    // SAFETY: the keys are AppKit's attribute-name constants and the values an NSFont and an NSColor, which is what they hold.
    unsafe {
        let keys: [&objc2_foundation::NSAttributedStringKey; 2] = [NSFontAttributeName, NSForegroundColorAttributeName];
        let font_obj: &AnyObject = font;
        let col_obj: &AnyObject = &col;
        let dict: Retained<NSDictionary<objc2_foundation::NSAttributedStringKey, AnyObject>> =
            NSDictionary::from_slices(&keys, &[font_obj, col_obj]);
        NSAttributedString::initWithString_attributes(NSAttributedString::alloc(), &NSString::from_str(text), Some(&dict))
    }
}

fn text_size(s: &NSAttributedString) -> NSSize {
    s.size()
}

impl Overlay {
    fn draw(&mut self, spec: &DrawSpec) {
        let ph = primary_height(self.mtm);
        // Grey text after the caret; a chip for a suggestion inside a text, or when there is no caret (then at the box); the chip of a typo wins.
        let mut grey_done = false;
        let mut chip_done = false;
        if let Some(g) = &spec.grey {
            if spec.caret.is_some() && !g.mid {
                grey_done = self.draw_grey(spec, g, ph);
            } else if spec.chip.is_none() {
                chip_done = self.draw_suggestion_chip(spec, g, ph);
            }
        }
        if let Some(c) = &spec.chip {
            chip_done = self.draw_typo(spec, c, ph);
        }
        if let Some(sc) = &spec.sentence {
            chip_done = self.draw_sentence(spec, sc, ph);
        }
        if !grey_done {
            self.grey.hide();
        }
        if !chip_done {
            self.chip.hide();
        }
        if !self.draw_marks(spec, ph) {
            self.marks.hide();
        }
    }

    fn draw_grey(&mut self, spec: &DrawSpec, g: &GreyDraw, ph: f64) -> bool {
        let Some(caret) = spec.caret else { return false };
        let k = if spec.size > 0.0 { spec.size } else { 1.0 };
        let size = spec.font.as_ref().and_then(|f| f.size).unwrap_or(caret.h * 0.75) * k;
        let font = font_for(&spec.font, &spec.app, size.max(6.0));
        let base = spec.font.as_ref().and_then(|f| f.color);
        let hi = self.look.high_contrast;
        let op = logic::grey_strength(spec.opacity.clamp(0.05, 1.0), hi);
        // The next word is dimmer, but not under Increase contrast.
        let op2 = logic::grey_strength(spec.opacity.clamp(0.05, 1.0) * 0.6, hi);
        let paint = |a: f64| match base {
            Some([r, gr, b, al]) => {
                Paint::Fixed(f64::from(r) / 255.0, f64::from(gr) / 255.0, f64::from(b) / 255.0, (f64::from(al) / 255.0) * a)
            }
            None => Paint::Label(a),
        };
        let s1 = attributed(&g.word, &font, &paint(op), Mode::default());
        let s2 = attributed(&g.next, &font, &paint(op2), Mode::default());
        let (w1, w2) = (text_size(&s1).width, text_size(&s2).width);
        let total = w1 + w2;
        if total <= 0.5 {
            return false;
        }
        let asc = font.ascender();
        let desc = -font.descender();
        let line_h = (asc + desc).ceil().max(1.0);
        let (x, w) = logic::grey_span(caret.x, spec.bounds.as_ref(), total, spec.rtl);
        if w < 2.0 {
            return false;
        }
        let top = logic::grey_top(&caret, asc, line_h);
        let frame = ns_rect(logic::to_appkit(Rect::new(x, top, w, line_h), ph));
        // Text is drawn from the bottom left of its line box: baseline at `desc` above it. Right to left: flush with the caret.
        let x0 = if spec.rtl { w - total } else { 0.0 };
        let ops = vec![
            Op::Text { text: g.word.clone(), font: font.clone(), paint: paint(op), at: (x0, 0.0) },
            Op::Text { text: g.next.clone(), font: font.clone(), paint: paint(op2), at: (x0 + w1, 0.0) },
        ];
        self.grey.put(frame, ops, self.look);
        super::report::emit_with(|| {
            super::report::Report::new("grey_frame")
                .rect("frame", Some(Rect::new(x, top, w, line_h)))
                .rect("caret", Some(caret))
                .num("font_size", size)
                .num("ascent", asc)
                .flag("program_font", spec.font.as_ref().is_some_and(|f| f.family.is_some()))
                .name("font", &font.fontName().to_string())
                .flag("program_color", base.is_some())
                .flag("rtl", spec.rtl)
        });
        true
    }

    /// A chip (Hydor's look): opaque ground, 8 pt corners, a hairline, the system's soft shadow; a 3 pt amber bar at the left for a word typed
    /// wrong, then the parts at 13 pt, then the Tab key cap (dim when Tab is not the chip's). Put above the anchor, or below when there is no
    /// room above; for a box without a caret just under its bottom-left corner, or above its top-left when there is no room below; inside the
    /// screen always.
    fn place_chip(&mut self, anchor: Anchor, parts: Vec<ChipPart>, bar: bool, ph: f64) -> bool {
        let font = NSFont::systemFontOfSize(13.0);
        let semibold = NSFont::systemFontOfSize_weight(13.0, 0.3);
        let cap_font = NSFont::systemFontOfSize(10.0);
        let (pad_x, pad_y, gap) = (10.0, 6.0, 7.0);
        struct Laid {
            text: String,
            font: Retained<NSFont>,
            paint: Paint,
            w: f64,
            h: f64,
            cap: bool,
        }
        let mut laid: Vec<Laid> = Vec::new();
        for p in &parts {
            let (f, text, paint, cap) = match p {
                ChipPart::Typed(t) | ChipPart::Plain(t) => (&font, t.as_str(), Paint::ChipText(1.0), false),
                ChipPart::Rest(t) => (&font, t.as_str(), Paint::ChipText(0.5), false),
                ChipPart::Next(t) => (&font, t.as_str(), Paint::ChipText(0.3), false),
                ChipPart::Strong(t) => (&semibold, t.as_str(), Paint::ChipText(1.0), false),
                ChipPart::Cap { dim } => (&cap_font, "Tab", Paint::ChipText(if *dim { 0.35 } else { 0.6 }), true),
            };
            if text.is_empty() {
                continue;
            }
            let sz = text_size(&attributed(text, f, &paint, Mode::default()));
            laid.push(Laid { text: text.to_string(), font: f.clone(), paint, w: sz.width, h: sz.height, cap });
        }
        let height = laid.iter().map(|l| l.h).fold(0.0, f64::max);
        let h = (height + 2.0 * pad_y).ceil();
        let mut x = if bar { 3.0 + 8.0 } else { pad_x };
        let mut ops: Vec<Op> = Vec::new();
        for l in laid {
            if l.cap {
                // The key cap stands a little apart from the word.
                x += gap;
                let (cw, ch) = (l.w + 9.0, l.h + 3.0);
                ops.push(Op::RoundRect { r: (x, (h - ch) / 2.0, cw, ch), radius: 4.0, fill: None, stroke: Some((l.paint.clone(), 0.75)) });
                ops.push(Op::Text { text: l.text, font: l.font, paint: l.paint, at: (x + 4.5, (h - l.h) / 2.0) });
                x += cw;
            } else {
                ops.push(Op::Text { text: l.text, font: l.font, paint: l.paint, at: (x, (h - l.h) / 2.0) });
                x += l.w;
            }
        }
        let w = (x + pad_x).ceil();
        ops.insert(0, Op::Chip { r: (0.0, 0.0, w, h), radius: 8.0, bar });
        let (cx, cy, how, target) = match anchor {
            Anchor::Over(r) => {
                // Above the rectangle (AppKit's y grows upwards); below it when there is no room above.
                let t = logic::to_appkit(r, ph);
                let screen = screen_frame_at(self.mtm, t.x, t.y);
                let mut cy = t.y + t.h + 4.0;
                if cy + h > screen.origin.y + screen.size.height - 4.0 {
                    cy = t.y - h - 4.0;
                }
                (clamp_x(t.x, w, &screen), cy, "over", r)
            }
            Anchor::AtBox(r) => {
                // Just under the box's bottom-left corner; above its top-left when there is no room below.
                let t = logic::to_appkit(r, ph);
                let screen = screen_frame_at(self.mtm, t.x, t.y + t.h / 2.0);
                let mut cy = t.y - h - 4.0;
                if cy < screen.origin.y + 4.0 {
                    cy = t.y + t.h + 4.0;
                }
                let cy = cy.min(screen.origin.y + screen.size.height - h - 4.0).max(screen.origin.y + 4.0);
                (clamp_x(t.x, w, &screen), cy, "box", r)
            }
        };
        let frame = NSRect::new(NSPoint::new(cx, cy), NSSize::new(w, h));
        self.chip.put(frame, ops, self.look);
        super::report::emit_with(|| {
            super::report::Report::new("chip_frame")
                .name("anchor", how)
                .flag("bar", bar)
                .rect("frame", Some(Rect::new(cx, ph - (cy + h), w, h)))
                .rect("target", Some(target))
        });
        true
    }

    /// A suggestion as a chip: the letters typed, the rest in grey, the next word dimmer, the Tab key cap. Over the caret, or at the box
    /// when the caret cannot be found.
    fn draw_suggestion_chip(&mut self, spec: &DrawSpec, g: &GreyDraw, ph: f64) -> bool {
        let anchor = match (spec.caret, spec.bounds) {
            (Some(c), _) => Anchor::Over(Rect { w: 1.0, ..c }),
            (None, Some(b)) => Anchor::AtBox(b),
            (None, None) => return false,
        };
        let mut parts = Vec::new();
        if !g.mid || !spec.typed.is_empty() {
            parts.push(ChipPart::Typed(spec.typed.clone()));
        }
        parts.push(ChipPart::Rest(g.word.clone()));
        parts.push(ChipPart::Next(g.next.clone()));
        parts.push(ChipPart::Cap { dim: false });
        self.place_chip(anchor, parts, false, ph)
    }

    /// The chip of a word typed wrong: the amber bar, the right word with the changed letters semibold, the Tab key cap (dim when Tab is not
    /// the chip's). Over the word; else over the caret; else at the box.
    fn draw_typo(&mut self, spec: &DrawSpec, c: &ChipDraw, ph: f64) -> bool {
        let anchor = match (spec.chip_target, spec.caret, spec.bounds) {
            (Some(t), _, _) => Anchor::Over(t),
            (None, Some(cr), _) => Anchor::Over(Rect { w: 1.0, ..cr }),
            (None, None, Some(b)) => Anchor::AtBox(b),
            _ => return false,
        };
        let d = diff_letters(&c.typed, &c.word);
        let mut parts = Vec::new();
        if !d.pre.is_empty() {
            parts.push(ChipPart::Plain(d.pre));
        }
        if !d.mid.is_empty() {
            parts.push(ChipPart::Strong(d.mid));
        }
        if !d.post.is_empty() {
            parts.push(ChipPart::Plain(d.post));
        }
        if parts.is_empty() {
            parts.push(ChipPart::Strong(c.word.clone()));
        }
        parts.push(ChipPart::Cap { dim: !c.tab });
        self.place_chip(anchor, parts, true, ph)
    }

    /// The chip of a corrected sentence: the amber bar, the sentence with its changed words semibold, the Tab key cap. By the caret (over it; at the box
    /// when the caret cannot be found). An Improve has no bar.
    fn draw_sentence(&mut self, spec: &DrawSpec, s: &SentenceDraw, ph: f64) -> bool {
        let anchor = match (spec.caret, spec.bounds) {
            (Some(c), _) => Anchor::Over(Rect { w: 1.0, ..c }),
            (None, Some(b)) => Anchor::AtBox(b),
            (None, None) => return false,
        };
        let mut parts: Vec<ChipPart> =
            s.parts.iter().map(|(t, changed)| if *changed { ChipPart::Strong(t.clone()) } else { ChipPart::Plain(t.clone()) }).collect();
        parts.push(ChipPart::Cap { dim: false });
        self.place_chip(anchor, parts, !s.improve, ph)
    }

    fn draw_marks(&mut self, spec: &DrawSpec, ph: f64) -> bool {
        if spec.marks.is_empty() {
            return false;
        }
        // One panel over the union of the marks.
        let rects: Vec<Rect> = spec.marks.iter().map(|r| logic::to_appkit(*r, ph)).collect();
        let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for r in &rects {
            x0 = x0.min(r.x);
            y0 = y0.min(r.y);
            x1 = x1.max(r.x + r.w);
            y1 = y1.max(r.y + r.h);
        }
        let pad = 3.0;
        let frame = NSRect::new(NSPoint::new(x0, y0 - pad), NSSize::new((x1 - x0).max(1.0), (y1 - y0) + pad));
        let ops = rects
            .iter()
            .map(|r| {
                let y = r.y - frame.origin.y + 1.0;
                Op::Line { from: (r.x - x0, y), to: (r.x - x0 + r.w, y), paint: Paint::Red(0.85), width: 1.5 }
            })
            .collect();
        self.marks.put(frame, ops, self.look);
        true
    }
}

enum ChipPart {
    /// The letters typed (full strength), the rest of the word (half), the next word (dimmer).
    Typed(String),
    Rest(String),
    Next(String),
    /// A word typed wrong, as it should be: the letters that stay, and the ones that changed (semibold).
    Plain(String),
    Strong(String),
    /// The Tab key cap; dim when Tab is not the chip's.
    Cap {
        dim: bool,
    },
}

/// What a chip is put by.
#[derive(Clone, Copy)]
enum Anchor {
    /// Above a rectangle (a word, the caret).
    Over(Rect),
    /// At a box whose caret is not known.
    AtBox(Rect),
}

fn clamp_x(x: f64, w: f64, screen: &NSRect) -> f64 {
    x.min(screen.origin.x + screen.size.width - w - 4.0).max(screen.origin.x + 4.0)
}
