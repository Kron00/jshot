//! Paints a document with CoreGraphics. The canvas and the exported file both
//! go through `paint`, so they cannot differ.
//!
//! All coordinates are image pixels with the origin at the top-left. Callers set
//! up a context whose y axis points down.

use super::{cg_rect, image};
use jshot_core::document::Document;
use jshot_core::draw::{Op, Path, Seg, TextRun};
use jshot_core::geometry::{Rect, Size};
use jshot_core::{Bitmap, Color};
use objc2::AllocAnyThread;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::*;
use objc2_core_foundation::{CFRetained, CGFloat};
use objc2_core_graphics::*;
use objc2_foundation::*;

pub fn cg_color(c: Color) -> CFRetained<CGColor> {
    let f = |v: u8| v as CGFloat / 255.0;
    CGColor::new_srgb(f(c.r), f(c.g), f(c.b), f(c.a))
}

pub fn ns_color(c: Color) -> Retained<NSColor> {
    let f = |v: u8| v as CGFloat / 255.0;
    NSColor::colorWithSRGBRed_green_blue_alpha(f(c.r), f(c.g), f(c.b), f(c.a))
}

pub fn add_path(ctx: &CGContext, p: &Path) {
    let c = Some(ctx);
    for s in &p.0 {
        match *s {
            Seg::Move(p) => CGContext::move_to_point(c, p.x, p.y),
            Seg::Line(p) => CGContext::add_line_to_point(c, p.x, p.y),
            Seg::Curve(a, b, p) => CGContext::add_curve_to_point(c, a.x, a.y, b.x, b.y, p.x, p.y),
            Seg::Close => CGContext::close_path(c),
        }
    }
}

/// Draws an image upright in a context whose y axis points down.
pub fn draw_image(ctx: &CGContext, img: &CGImage, at: &Rect) {
    let c = Some(ctx);
    CGContext::save_g_state(c);
    CGContext::translate_ctm(c, at.x, at.bottom());
    CGContext::scale_ctm(c, 1.0, -1.0);
    CGContext::draw_image(c, cg_rect(&Rect { x: 0.0, y: 0.0, ..*at }), Some(img));
    CGContext::restore_g_state(c);
}

pub fn paint(ctx: &CGContext, ops: &[Op]) {
    let c = Some(ctx);
    for op in ops {
        CGContext::save_g_state(c);
        CGContext::begin_path(c);
        match op {
            Op::Fill { path, color } => {
                add_path(ctx, path);
                CGContext::set_fill_color_with_color(c, Some(&cg_color(*color)));
                CGContext::fill_path(c);
            }
            Op::Stroke { path, color, width } => {
                CGContext::set_line_cap(c, CGLineCap::Round);
                stroke(ctx, path, *color, *width);
            }
            Op::Highlight { path, color, width, on_dark } => {
                CGContext::set_line_cap(c, CGLineCap::Butt);
                CGContext::set_blend_mode(c, if *on_dark { CGBlendMode::Screen } else { CGBlendMode::Multiply });
                stroke(ctx, path, *color, *width);
            }
            Op::Image { image: b, at } => {
                CGContext::set_interpolation_quality(c, CGInterpolationQuality::None);
                draw_image(ctx, &image::to_cg(b), at);
            }
            Op::Text(t) => paint_text(ctx, t),
        }
        CGContext::restore_g_state(c);
    }
}

fn stroke(ctx: &CGContext, path: &Path, color: Color, width: f64) {
    let c = Some(ctx);
    add_path(ctx, path);
    CGContext::set_stroke_color_with_color(c, Some(&cg_color(color)));
    CGContext::set_line_width(c, width);
    CGContext::set_line_join(c, CGLineJoin::Round);
    CGContext::stroke_path(c);
}

// ---- Text ----------------------------------------------------------------

pub fn font(size: f64) -> Retained<NSFont> {
    NSFont::systemFontOfSize_weight(size, unsafe { NSFontWeightSemibold })
}

fn attributed(text: &str, size: f64, color: Color, stroke: Option<(Color, f64)>) -> Retained<NSAttributedString> {
    let mut keys: Vec<&NSString> = unsafe { vec![NSFontAttributeName, NSForegroundColorAttributeName] };
    let mut values: Vec<Retained<AnyObject>> = vec![font(size).into(), ns_color(color).into()];
    if let Some((c, percent)) = stroke {
        keys.extend(unsafe { [NSStrokeColorAttributeName, NSStrokeWidthAttributeName] });
        values.extend([Retained::<AnyObject>::from(ns_color(c)), NSNumber::new_f64(percent).into()]);
    }
    let dict = NSDictionary::from_retained_objects(&keys, &values);
    unsafe {
        NSAttributedString::initWithString_attributes(
            NSAttributedString::alloc(),
            &NSString::from_str(text),
            Some(&dict),
        )
    }
}

/// The space a text block needs, in the same units as `size`.
pub fn measure_text(text: &str, size: f64) -> Size {
    // An empty last line still needs its height while typing.
    let text = if text.is_empty() || text.ends_with('\n') { format!("{text} ") } else { text.into() };
    let s = attributed(&text, size, Color::BLACK, None).size();
    Size { w: s.width.ceil(), h: s.height.ceil() }
}

fn paint_text(ctx: &CGContext, t: &TextRun) {
    let ns = NSGraphicsContext::graphicsContextWithCGContext_flipped(ctx, true);
    NSGraphicsContext::saveGraphicsState_class();
    NSGraphicsContext::setCurrentContext(Some(&ns));
    let p = NSPoint { x: t.at.x, y: t.at.y };
    CGContext::set_line_join(Some(ctx), CGLineJoin::Round);
    attributed(&t.text, t.size, t.color, Some((t.outline, 14.0))).drawAtPoint(p);
    attributed(&t.text, t.size, t.color, None).drawAtPoint(p);
    NSGraphicsContext::restoreGraphicsState_class();
}

// ---- Export --------------------------------------------------------------

/// Makes the y axis of a bitmap context point down.
pub fn flip(ctx: &CGContext, height: f64) {
    CGContext::translate_ctm(Some(ctx), 0.0, height);
    CGContext::scale_ctm(Some(ctx), 1.0, -1.0);
}

/// The finished picture: crop, pixelation and annotations applied.
pub fn export(doc: &Document) -> Bitmap {
    let (base, crop) = (doc.base(), doc.crop());
    if doc.items().is_empty() {
        return base.crop(base.clip(&crop).expect("the crop is inside the image"));
    }
    let mut out = Bitmap::new(crop.w as usize, crop.h as usize, base.scale);
    let ctx = image::context(&mut out);
    flip(&ctx, crop.h);
    CGContext::translate_ctm(Some(&ctx), -crop.x, -crop.y);
    draw_image(&ctx, &image::to_cg(base), &base.bounds());
    paint(&ctx, &doc.ops());
    drop(ctx);
    out
}
