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
//! Nothing here logs text.

use crate::logic;
use grayling_app::system::{Font, Rect};
use grayling_typing::logic::diff_letters;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AllocAnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSAccessibility, NSAttributedStringNSStringDrawing, NSBackingStoreType, NSBezierPath, NSColor, NSFont, NSFontAttributeName,
    NSForegroundColorAttributeName, NSPanel, NSScreen, NSView, NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_foundation::{NSAttributedString, NSDictionary, NSPoint, NSRect, NSSize, NSString};
use std::cell::RefCell;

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

/// Everything the overlay draws, with every place resolved (Accessibility coordinates).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DrawSpec {
    pub grey: Option<GreyDraw>,
    pub chip: Option<ChipDraw>,
    pub caret: Option<Rect>,
    pub bounds: Option<Rect>,
    pub font: Option<Font>,
    pub rtl: bool,
    pub size: f64,
    pub opacity: f64,
    /// The words typed wrong, one rectangle each (their first line).
    pub marks: Vec<Rect>,
    /// Where the typo chip goes (the rectangle of its word).
    pub chip_target: Option<Rect>,
}

// ---- drawing view

#[derive(Clone)]
enum Paint {
    Fixed(f64, f64, f64, f64),
    Label(f64),
    SecondaryLabel,
    Background,
    Separator,
    Quaternary,
    Red(f64),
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
    Line {
        from: (f64, f64),
        to: (f64, f64),
        paint: Paint,
        width: f64,
    },
}

fn color(p: &Paint) -> Retained<NSColor> {
    match p {
        Paint::Fixed(r, g, b, a) => NSColor::colorWithSRGBRed_green_blue_alpha(*r, *g, *b, *a),
        Paint::Label(a) => NSColor::labelColor().colorWithAlphaComponent(*a),
        Paint::SecondaryLabel => NSColor::secondaryLabelColor(),
        Paint::Background => NSColor::controlBackgroundColor(),
        Paint::Separator => NSColor::separatorColor(),
        Paint::Quaternary => NSColor::quaternaryLabelColor(),
        Paint::Red(a) => NSColor::systemRedColor().colorWithAlphaComponent(*a),
    }
}

#[derive(Default)]
struct Ivars {
    ops: RefCell<Vec<Op>>,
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
            for op in self.ivars().ops.borrow().iter() {
                match op {
                    Op::Text { text, font, paint, at } => {
                        attributed(text, font, paint).drawAtPoint(NSPoint::new(at.0, at.1));
                    }
                    Op::RoundRect { r, radius, fill, stroke } => {
                        let rect = NSRect::new(NSPoint::new(r.0, r.1), NSSize::new(r.2, r.3));
                        let path = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect, *radius, *radius);
                        if let Some(f) = fill {
                            color(f).setFill();
                            path.fill();
                        }
                        if let Some((c, w)) = stroke {
                            color(c).set();
                            path.setLineWidth(*w);
                            path.stroke();
                        }
                    }
                    Op::Line { from, to, paint, width } => {
                        let path = NSBezierPath::bezierPath();
                        path.moveToPoint(NSPoint::new(from.0, from.1));
                        path.lineToPoint(NSPoint::new(to.0, to.1));
                        path.setLineWidth(*width);
                        color(paint).set();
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

    fn set_ops(&self, ops: Vec<Op>) {
        *self.ivars().ops.borrow_mut() = ops;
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
    fn put(&mut self, frame: NSRect, ops: Vec<Op>) {
        self.view.set_ops(ops);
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
            grey: PaintPanel::new(mtm, false),
            chip: PaintPanel::new(mtm, true),
            marks: PaintPanel::new(mtm, false),
        });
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

fn font_for(f: &Option<Font>, size: f64, bold: bool) -> Retained<NSFont> {
    if !bold
        && let Some(name) = f.as_ref().and_then(|f| f.family.as_deref())
        && let Some(font) = NSFont::fontWithName_size(&NSString::from_str(name), size)
    {
        return font;
    }
    if bold { NSFont::boldSystemFontOfSize(size) } else { NSFont::systemFontOfSize(size) }
}

fn attributed(text: &str, font: &NSFont, paint: &Paint) -> Retained<NSAttributedString> {
    let col = color(paint);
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
        // The chip of a typo wins over a chip of a suggestion inside a text; plain grey text goes to its own panel.
        let mut grey_done = false;
        let mut chip_done = false;
        if let Some(g) = &spec.grey {
            if g.mid {
                if spec.chip.is_none() {
                    chip_done = self.draw_mid(spec, g, ph);
                }
            } else {
                grey_done = self.draw_grey(spec, g, ph);
            }
        }
        if let Some(c) = &spec.chip {
            chip_done = self.draw_typo(spec, c, ph);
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
        let font = font_for(&spec.font, size.max(6.0), false);
        let base = spec.font.as_ref().and_then(|f| f.color);
        let op = spec.opacity.clamp(0.05, 1.0);
        let paint = |a: f64| match base {
            Some([r, gr, b, al]) => {
                Paint::Fixed(f64::from(r) / 255.0, f64::from(gr) / 255.0, f64::from(b) / 255.0, (f64::from(al) / 255.0) * a)
            }
            None => Paint::Label(a),
        };
        let s1 = attributed(&g.word, &font, &paint(op));
        let s2 = attributed(&g.next, &font, &paint(op * 0.6));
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
            Op::Text { text: g.next.clone(), font: font.clone(), paint: paint(op * 0.6), at: (x0 + w1, 0.0) },
        ];
        self.grey.put(frame, ops);
        super::report::emit_with(|| {
            super::report::Report::new("grey_frame")
                .rect("frame", Some(Rect::new(x, top, w, line_h)))
                .rect("caret", Some(caret))
                .num("font_size", size)
                .num("ascent", asc)
                .flag("program_font", spec.font.as_ref().is_some_and(|f| f.family.is_some()))
                .flag("program_color", base.is_some())
                .flag("rtl", spec.rtl)
        });
        true
    }

    /// A chip: rounded, with a key cap, over `target` (Accessibility coordinates).
    fn place_chip(&mut self, target: Rect, parts: Vec<ChipPart>, ph: f64) -> bool {
        let font = NSFont::systemFontOfSize(12.0);
        let cap_font = NSFont::systemFontOfSize(10.0);
        let (pad_x, pad_y, gap) = (8.0, 4.0, 6.0);
        let mut ops: Vec<Op> = Vec::new();
        let mut x = pad_x;
        let mut height = 0.0f64;
        // First pass: sizes.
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
            let (f, text, paint) = match p {
                ChipPart::Cap(t) => (&cap_font, t.as_str(), Paint::SecondaryLabel),
                ChipPart::Plain(t) => (&font, t.as_str(), Paint::Label(1.0)),
                ChipPart::Dim(t) => (&font, t.as_str(), Paint::SecondaryLabel),
                ChipPart::Strong(t) => {
                    let bold = NSFont::boldSystemFontOfSize(12.0);
                    let sz = text_size(&attributed(t, &bold, &Paint::Label(1.0)));
                    laid.push(Laid { text: t.clone(), font: bold, paint: Paint::Label(1.0), w: sz.width, h: sz.height, cap: false });
                    continue;
                }
            };
            let sz = text_size(&attributed(text, f, &paint));
            laid.push(Laid {
                text: text.to_string(),
                font: f.clone(),
                paint,
                w: sz.width,
                h: sz.height,
                cap: matches!(p, ChipPart::Cap(_)),
            });
        }
        for l in &laid {
            height = height.max(l.h);
        }
        let h = (height + 2.0 * pad_y).ceil();
        // Second pass: positions.
        for l in laid {
            if l.cap {
                let (cw, ch) = (l.w + 8.0, l.h + 2.0);
                ops.push(Op::RoundRect {
                    r: (x, (h - ch) / 2.0, cw, ch),
                    radius: 4.0,
                    fill: Some(Paint::Quaternary),
                    stroke: Some((Paint::Separator, 0.5)),
                });
                ops.push(Op::Text { text: l.text, font: l.font, paint: l.paint, at: (x + 4.0, (h - l.h) / 2.0) });
                x += cw + gap;
            } else {
                ops.push(Op::Text { text: l.text, font: l.font, paint: l.paint, at: (x, (h - l.h) / 2.0) });
                x += l.w;
            }
        }
        let w = (x + pad_x - if matches!(parts.last(), Some(ChipPart::Cap(_))) { gap } else { 0.0 }).ceil();
        ops.insert(
            0,
            Op::RoundRect {
                r: (0.5, 0.5, w - 1.0, h - 1.0),
                radius: 7.0,
                fill: Some(Paint::Background),
                stroke: Some((Paint::Separator, 1.0)),
            },
        );
        // Above the target (Accessibility coordinates grow downward); below it when there is no room above.
        let t = logic::to_appkit(target, ph);
        let screen = screen_frame_at(self.mtm, t.x, t.y);
        let mut cx = t.x;
        cx = cx.min(screen.origin.x + screen.size.width - w - 4.0).max(screen.origin.x + 4.0);
        let mut cy = t.y + t.h + 4.0;
        if cy + h > screen.origin.y + screen.size.height - 4.0 {
            cy = t.y - h - 4.0;
        }
        let frame = NSRect::new(NSPoint::new(cx, cy), NSSize::new(w, h));
        self.chip.put(frame, ops);
        super::report::emit_with(|| {
            super::report::Report::new("chip_frame").rect("frame", Some(Rect::new(cx, ph - (cy + h), w, h))).rect("target", Some(target))
        });
        true
    }

    fn draw_mid(&mut self, spec: &DrawSpec, g: &GreyDraw, ph: f64) -> bool {
        let Some(caret) = spec.caret else { return false };
        let mut parts = vec![ChipPart::Plain(g.word.clone())];
        if !g.next.is_empty() {
            parts.push(ChipPart::Dim(g.next.clone()));
        }
        parts.push(ChipPart::Cap("Tab".into()));
        self.place_chip(Rect { w: 1.0, ..caret }, parts, ph)
    }

    fn draw_typo(&mut self, spec: &DrawSpec, c: &ChipDraw, ph: f64) -> bool {
        let Some(target) = spec.chip_target.or(spec.caret) else { return false };
        let d = diff_letters(&c.typed, &c.word);
        let mut parts = Vec::new();
        if c.tab {
            parts.push(ChipPart::Cap("Tab".into()));
        }
        if !d.pre.is_empty() {
            parts.push(ChipPart::Dim(d.pre));
        }
        if !d.mid.is_empty() {
            parts.push(ChipPart::Strong(d.mid));
        }
        if !d.post.is_empty() {
            parts.push(ChipPart::Dim(d.post));
        }
        if parts.iter().all(|p| matches!(p, ChipPart::Cap(_))) {
            parts.push(ChipPart::Strong(c.word.clone()));
        }
        self.place_chip(target, parts, ph)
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
        self.marks.put(frame, ops);
        true
    }
}

enum ChipPart {
    Plain(String),
    Dim(String),
    Strong(String),
    Cap(String),
}
