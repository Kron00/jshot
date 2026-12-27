//! AppKit already clips to the dirty region. Keep the image provider alive
//! between paints, and put selection furniture outside the export path.
use super::{State, render, sys};
use jshot_core::document::Shape;
use jshot_core::geometry::rect;
use jshot_core::{Color, Rect};
use objc2_app_kit::*;
use objc2_core_graphics::CGContext as C;
use objc2_foundation::NSRect;

pub fn draw(state: &State, dirty: NSRect) {
    let Some(graphics) = NSGraphicsContext::currentContext() else { return };
    let ctx = graphics.CGContext();
    let c = Some(&*ctx);
    let m = state.model.borrow();
    let v = state.viewport.get();
    let doc = &m.doc;
    C::save_g_state(c);
    C::clip_to_rect(c, dirty);
    C::set_fill_color_with_color(c, Some(&NSColor::underPageBackgroundColor().CGColor()));
    C::fill_rect(c, dirty);
    C::translate_ctm(c, v.origin.x, v.origin.y);
    C::scale_ctm(c, v.scale, v.scale);
    let pixel = 1.0 / v.scale;
    let crop = sys::cg_rect(&doc.crop());
    C::save_g_state(c);
    C::clip_to_rect(c, crop);
    render::draw_image(&ctx, &state.image, &doc.base().bounds());
    render::paint(&ctx, &doc.ops());
    if let Some(area) = m.crop_preview {
        C::add_rect(c, crop);
        C::add_rect(c, sys::cg_rect(&area));
        C::eo_clip(c);
        C::set_rgb_fill_color(c, 0.0, 0.0, 0.0, 0.45);
        C::fill_rect(c, crop);
    }
    C::restore_g_state(c);

    let white = render::cg_color(Color::WHITE);
    let accent = NSColor::controlAccentColor().CGColor();
    let outline = |r: Rect| {
        C::set_stroke_color_with_color(c, Some(&white));
        C::stroke_rect_with_width(c, sys::cg_rect(&r), 2.5 * pixel);
        C::set_stroke_color_with_color(c, Some(&accent));
        C::stroke_rect_with_width(c, sys::cg_rect(&r), pixel);
    };
    if let Some(area) = m.crop_preview {
        outline(area);
    } else if let Some(id) = m.selected
        && state.text.borrow().is_none()
        && let Some(item) = doc.item(id)
    {
        if !matches!(item.shape, Shape::Arrow { .. }) {
            let inset = match item.shape {
                Shape::Highlighter(_) => item.style.width * doc.scale() * 2.0,
                Shape::Pen(_) => item.style.width * doc.scale() / 2.0,
                Shape::Text { .. } => 2.0 * pixel,
                _ => 0.0,
            };
            outline(doc.bounds(item).inset(-inset));
        }
        C::set_fill_color_with_color(c, Some(&white));
        C::set_stroke_color_with_color(c, Some(&accent));
        C::set_line_width(c, 1.5 * pixel);
        for (_, p) in doc.handles(id) {
            let d = 4.0 * pixel;
            let circle = sys::cg_rect(&rect(p.x - d, p.y - d, 2.0 * d, 2.0 * d));
            C::fill_ellipse_in_rect(c, circle);
            C::stroke_ellipse_in_rect(c, circle);
        }
    }
    C::restore_g_state(c);
}
