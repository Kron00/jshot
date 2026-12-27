use super::{Canvas, Markup, Tool, frame, render};
use crate::mac::ui::{button, label, symbol};
use block2::RcBlock;
use jshot_core::color::{Color, rgb};
use objc2::rc::Retained;
use objc2::runtime::Bool;
use objc2::{MainThreadOnly, sel};
use objc2_app_kit::*;
use objc2_core_graphics::{CGContext as C, CGLineCap, CGLineJoin};
use objc2_foundation::*;

pub const TOOLS: [(Tool, &str, &str, &str); 8] = [
    (Tool::Select, "cursorarrow", "Select", "v"),
    (Tool::Arrow, "arrow.up.right", "Arrow", "a"),
    (Tool::Box, "rectangle", "Box", "b"),
    (Tool::Pen, "pencil.tip", "Pen", "p"),
    (Tool::Highlighter, "highlighter", "Highlighter", "h"),
    (Tool::Text, "textformat", "Text", "t"),
    (Tool::Pixelate, "square.grid.3x3.fill", "Pixelate", "x"),
    (Tool::Crop, "crop", "Crop", "c"),
];
pub const COLORS: [(Color, &str); 7] = [
    (rgb(0xff3b30), "Red"),
    (rgb(0xff9500), "Orange"),
    (rgb(0xffcc00), "Yellow"),
    (rgb(0x34c759), "Green"),
    (rgb(0x007aff), "Blue"),
    (Color::BLACK, "Black"),
    (Color::WHITE, "White"),
];
pub const WIDTHS: [f64; 3] = [2.0, 4.0, 6.0];

// A thin contrasting edge keeps white and black visible on either toolbar.
fn dot(name: &str, diameter: f64, color: Option<Color>, checked: bool) -> Retained<NSImage> {
    let draw = RcBlock::new(move |_: NSRect| -> Bool {
        let Some(graphics) = NSGraphicsContext::currentContext() else { return Bool::NO };
        let ctx = graphics.CGContext();
        let c = Some(&*ctx);
        let ink = color.unwrap_or(Color::BLACK);
        let contrast = if ink.luminance() > 0.40 { Color::BLACK } else { Color::WHITE };
        let offset = (18.0 - diameter) / 2.0;
        let circle = frame(offset, offset, diameter, diameter);
        C::set_fill_color_with_color(c, Some(&render::cg_color(ink)));
        C::fill_ellipse_in_rect(c, circle);
        if color.is_some() {
            C::set_stroke_color_with_color(c, Some(&render::cg_color(contrast.with_alpha(0.32))));
            C::set_line_width(c, 0.7);
            C::stroke_ellipse_in_rect(c, circle);
        }
        if checked {
            C::set_line_cap(c, CGLineCap::Round);
            C::set_line_join(c, CGLineJoin::Round);
            C::set_stroke_color_with_color(c, Some(&render::cg_color(contrast)));
            C::set_line_width(c, 1.7);
            C::move_to_point(c, 5.5, 9.0);
            C::add_line_to_point(c, 8.0, 11.5);
            C::add_line_to_point(c, 12.5, 6.0);
            C::stroke_path(c);
        }
        Bool::YES
    });
    let image = NSImage::imageWithSize_flipped_drawingHandler(NSSize { width: 18.0, height: 18.0 }, true, &draw);
    image.setAccessibilityDescription(Some(&NSString::from_str(name)));
    image.setTemplate(color.is_none());
    image
}

pub struct Controls {
    tools: Retained<NSSegmentedControl>,
    history: Retained<NSSegmentedControl>,
    colors: Vec<Retained<NSButton>>,
    widths: Retained<NSSegmentedControl>,
    size: Retained<NSTextField>,
    zoom: Retained<NSButton>,
}

impl Controls {
    pub fn new(root: &NSView, canvas: &Canvas) -> Self {
        use NSAutoresizingMaskOptions as Mask;
        let center = Mask::ViewMinXMargin | Mask::ViewMaxXMargin;
        let top = Mask::ViewMinYMargin;
        let right = Mask::ViewMinXMargin;
        let (w, h) = (root.bounds().size.width, root.bounds().size.height);
        let segments = |title, at, count, action, mask| {
            let c = NSSegmentedControl::initWithFrame(NSSegmentedControl::alloc(root.mtm()), at);
            c.setSegmentCount(count);
            c.setAccessibilityLabel(Some(&NSString::from_str(title)));
            c.setAutoresizingMask(mask);
            unsafe {
                c.setTarget(Some(canvas));
                c.setAction(Some(action));
            }
            root.addSubview(&c);
            c
        };
        let history = segments("History", frame(13.0, h - 39.0, 78.0, 32.0), 2, sel!(history:), top);
        history.setTrackingMode(NSSegmentSwitchTracking::Momentary);
        for (i, name, title) in [(0, "arrow.uturn.backward", "Undo"), (1, "arrow.uturn.forward", "Redo")] {
            history.setImage_forSegment(Some(&symbol(name, title)), i);
            history.setToolTip_forSegment(Some(&NSString::from_str(title)), i);
        }
        let tools = segments("Tools", frame((w - 336.0) / 2.0, h - 39.0, 336.0, 32.0), 8, sel!(tool:), center | top);
        for (i, (_, name, title, key)) in TOOLS.iter().enumerate() {
            tools.setImage_forSegment(Some(&symbol(name, title)), i as isize);
            let hint = format!("{title} ({})", key.to_uppercase());
            tools.setToolTip_forSegment(Some(&NSString::from_str(&hint)), i as isize);
        }
        let copy = button(root, "Copy", frame(w - 96.0, h - 39.0, 84.0, 32.0), canvas, sel!(copy:));
        copy.setKeyEquivalent(ns_string!("\r"));
        copy.setToolTip(Some(ns_string!("Copy and close (⌘C)")));
        copy.setAutoresizingMask(right | top);

        let mut colors = Vec::new();
        for (i, (color, name)) in COLORS.iter().enumerate() {
            let x = w / 2.0 - 153.0 + i as f64 * 26.0;
            let b = button(root, name, frame(x, 9.0, 24.0, 26.0), canvas, sel!(color:));
            b.setTag(i as isize);
            b.setBordered(false);
            b.setImagePosition(NSCellImagePosition::ImageOnly);
            b.setButtonType(NSButtonType::Toggle);
            b.setImage(Some(&dot(name, 15.0, Some(*color), false)));
            b.setAlternateImage(Some(&dot(name, 15.0, Some(*color), true)));
            b.setToolTip(Some(&NSString::from_str(name)));
            b.setAutoresizingMask(center);
            colors.push(b);
        }
        let widths =
            segments("Stroke width or text size", frame(w / 2.0 + 40.0, 6.0, 112.0, 32.0), 3, sel!(width:), center);
        for (i, diameter, name) in [(0, 4.0, "Thin"), (1, 7.0, "Medium"), (2, 10.0, "Thick")] {
            widths.setImage_forSegment(Some(&dot(name, diameter, None, false)), i);
            widths.setToolTip_forSegment(Some(&NSString::from_str(name)), i);
        }
        let size = label(root, "", frame(16.0, 12.0, 124.0, 18.0));
        size.setFont(Some(&NSFont::systemFontOfSize(11.0)));
        size.setTextColor(Some(&NSColor::secondaryLabelColor()));
        let zoom = button(root, "", frame(w - 89.0, 7.0, 76.0, 30.0), canvas, sel!(fit:));
        zoom.setBordered(false);
        zoom.setToolTip(Some(ns_string!("Fit to window (⌘0)")));
        zoom.setAutoresizingMask(right);
        Self { tools, history, colors, widths, size, zoom }
    }

    pub fn update(&self, model: &Markup, scale: f64) {
        let crop = model.doc.crop();
        self.size.setStringValue(&NSString::from_str(&format!("{:.0} × {:.0}", crop.w, crop.h)));
        self.zoom.setTitle(&NSString::from_str(&format!("{:.0}%", scale * model.doc.scale() * 100.0)));
        self.zoom.setAccessibilityLabel(Some(ns_string!("Fit to window")));
        self.tools.setSelectedSegment(TOOLS.iter().position(|t| t.0 == model.tool).unwrap() as isize);
        self.history.setEnabled_forSegment(model.doc.can_undo(), 0);
        self.history.setEnabled_forSegment(model.doc.can_redo(), 1);
        let style = model.style();
        self.widths.setHidden(style.is_none());
        for (button, (color, name)) in self.colors.iter().zip(COLORS) {
            button.setHidden(style.is_none());
            if let Some(style) = style {
                let selected = color == style.color;
                button.setState(if selected { NSControlStateValueOn } else { NSControlStateValueOff });
                let label = if selected { format!("{name}, selected") } else { name.to_string() };
                button.setAccessibilityLabel(Some(&NSString::from_str(&label)));
            }
        }
        if let Some(style) = style {
            self.widths.setSelectedSegment(WIDTHS.iter().position(|w| *w == style.width).unwrap_or(1) as isize);
        }
    }
}
