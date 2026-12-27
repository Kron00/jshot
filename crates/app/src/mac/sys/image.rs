//! Moving pixels between Rust and CoreGraphics.

use jshot_core::Bitmap;
use objc2_core_foundation::{CFRetained, CGPoint, CGRect, CGSize};
use objc2_core_graphics::*;
use std::ffi::c_void;
use std::ptr::{NonNull, null};
use std::sync::Arc;

/// RGBA, premultiplied: the layout of [`Bitmap`].
const INFO: u32 = CGImageAlphaInfo::PremultipliedLast.0 | CGImageByteOrderInfo::Order32Big.0;

pub fn srgb() -> CFRetained<CGColorSpace> {
    CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB })).expect("sRGB")
}

/// A drawing context whose pixels are the bitmap's own.
pub fn context(b: &mut Bitmap) -> CFRetained<CGContext> {
    let (w, h) = (b.width(), b.height());
    let data = b.data_mut().as_mut_ptr().cast();
    // Safety: the buffer is w * h * 4 bytes. Callers drop the context before the bitmap.
    unsafe { CGBitmapContextCreate(data, w, h, 8, w * 4, Some(&srgb()), INFO) }.expect("bitmap context")
}

/// Copies a CGImage of any format into a bitmap, converting to sRGB.
pub fn to_bitmap(image: &CGImage, scale: f64) -> Bitmap {
    let (w, h) = (CGImage::width(Some(image)), CGImage::height(Some(image)));
    let mut b = Bitmap::new(w, h, scale);
    let ctx = context(&mut b);
    CGContext::set_blend_mode(Some(&ctx), CGBlendMode::Copy);
    CGContext::set_interpolation_quality(Some(&ctx), CGInterpolationQuality::None);
    let all = CGRect { origin: CGPoint::ZERO, size: CGSize { width: w as f64, height: h as f64 } };
    CGContext::draw_image(Some(&ctx), all, Some(image));
    drop(ctx);
    b
}

/// A CGImage that shares the bitmap's memory. Nothing is copied.
pub fn to_cg(b: &Arc<Bitmap>) -> CFRetained<CGImage> {
    unsafe extern "C-unwind" fn release(info: *mut c_void, _: NonNull<c_void>, _: usize) {
        drop(unsafe { Box::from_raw(info.cast::<Arc<Bitmap>>()) });
    }
    let info = Box::into_raw(Box::new(b.clone())).cast();
    let data = b.data();
    // Safety: the provider owns a clone of the Arc, and a shared Bitmap never changes.
    unsafe {
        let provider =
            CGDataProvider::with_data(info, data.as_ptr().cast(), data.len(), Some(release)).expect("provider");
        CGImage::new(
            b.width(),
            b.height(),
            8,
            32,
            b.width() * 4,
            Some(&srgb()),
            CGBitmapInfo(INFO),
            Some(&provider),
            null(),
            true,
            CGColorRenderingIntent::RenderingIntentDefault,
        )
        .expect("image")
    }
}

pub fn crop(image: &CGImage, r: CGRect) -> Option<CFRetained<CGImage>> {
    CGImage::with_image_in_rect(Some(image), r)
}
