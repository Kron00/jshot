//! Pixels: RGBA, 8 bits per channel, sRGB, premultiplied alpha, no row padding.
//! That is the layout CoreGraphics can read and draw into without conversion.

use crate::{Color, Rect};
use std::io;

/// A whole-pixel rectangle that is always inside the bitmap it came from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct IRect {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

#[derive(Clone, PartialEq)]
pub struct Bitmap {
    width: usize,
    height: usize,
    /// Pixels per point: 2.0 for a Retina capture. Sets the DPI of saved files.
    pub scale: f64,
    data: Vec<u8>,
}

impl std::fmt::Debug for Bitmap {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Bitmap({}x{} @{}x)", self.width, self.height, self.scale)
    }
}

impl Bitmap {
    pub fn new(width: usize, height: usize, scale: f64) -> Bitmap {
        Bitmap { width, height, scale, data: vec![0; width * height * 4] }
    }

    /// `data` must hold exactly `width * height` premultiplied RGBA pixels.
    pub fn from_rgba(width: usize, height: usize, scale: f64, data: Vec<u8>) -> Bitmap {
        assert_eq!(data.len(), width * height * 4, "pixel buffer has the wrong size");
        Bitmap { width, height, scale, data }
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    pub fn data(&self) -> &[u8] {
        &self.data
    }

    pub fn data_mut(&mut self) -> &mut [u8] {
        &mut self.data
    }

    pub fn bounds(&self) -> Rect {
        crate::geometry::rect(0.0, 0.0, self.width as f64, self.height as f64)
    }

    pub fn row(&self, y: usize) -> &[u8] {
        &self.data[y * self.width * 4..][..self.width * 4]
    }

    fn row_mut(&mut self, y: usize) -> &mut [u8] {
        let w = self.width * 4;
        &mut self.data[y * w..][..w]
    }

    /// The part of `r` inside the bitmap, on whole pixels. `None` if they do not meet.
    pub fn clip(&self, r: &Rect) -> Option<IRect> {
        let r = r.rounded().intersect(&self.bounds());
        (r.w >= 1.0 && r.h >= 1.0).then_some(IRect {
            x: r.x as usize,
            y: r.y as usize,
            w: r.w as usize,
            h: r.h as usize,
        })
    }

    pub fn crop(&self, r: IRect) -> Bitmap {
        let mut data = Vec::with_capacity(r.w * r.h * 4);
        for y in r.y..r.y + r.h {
            data.extend_from_slice(&self.row(y)[r.x * 4..(r.x + r.w) * 4]);
        }
        Bitmap::from_rgba(r.w, r.h, self.scale, data)
    }

    pub fn pixel(&self, x: usize, y: usize) -> Option<Color> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let p = &self.row(y)[x * 4..x * 4 + 4];
        Some(unpremultiply([p[0], p[1], p[2], p[3]]))
    }

    pub fn set_pixel(&mut self, x: usize, y: usize, c: Color) {
        let m = |v: u8| (v as u32 * c.a as u32 / 255) as u8;
        self.row_mut(y)[x * 4..x * 4 + 4].copy_from_slice(&[m(c.r), m(c.g), m(c.b), c.a]);
    }

    fn average(&self, r: IRect) -> [u8; 4] {
        let mut sum = [0u64; 4];
        for y in r.y..r.y + r.h {
            for p in self.row(y)[r.x * 4..(r.x + r.w) * 4].as_chunks::<4>().0 {
                for (s, v) in sum.iter_mut().zip(p) {
                    *s += *v as u64;
                }
            }
        }
        let n = (r.w * r.h).max(1) as u64;
        sum.map(|s| ((s + n / 2) / n) as u8)
    }

    pub fn is_opaque(&self) -> bool {
        self.data.as_chunks::<4>().0.iter().all(|p| p[3] == 255)
    }

    /// Edge of one mosaic block for a region this size, in pixels.
    ///
    /// Blocks are at least 8 points wide. Smaller ones leave enough of the
    /// letter shapes for text to be recovered.
    fn block_size(&self, r: IRect) -> usize {
        let min = (8.0 * self.scale).round().max(6.0) as usize;
        (r.w.min(r.h) / 12).clamp(min, min * 4)
    }

    pub fn pixelated(&self, r: IRect) -> Bitmap {
        let block = self.block_size(r);
        let mut out = Bitmap::new(r.w, r.h, self.scale);
        for by in (0..r.h).step_by(block) {
            for bx in (0..r.w).step_by(block) {
                let (bw, bh) = (block.min(r.w - bx), block.min(r.h - by));
                let c = self.average(IRect { x: r.x + bx, y: r.y + by, w: bw, h: bh });
                for y in by..by + bh {
                    for p in out.row_mut(y)[bx * 4..(bx + bw) * 4].as_chunks_mut::<4>().0 {
                        p.copy_from_slice(&c);
                    }
                }
            }
        }
        out
    }

    pub fn to_png(&self) -> io::Result<Vec<u8>> {
        let opaque = self.is_opaque();
        let mut out = Vec::with_capacity(self.data.len() / 8 + 1024);
        let mut enc = png::Encoder::new(&mut out, self.width as u32, self.height as u32);
        enc.set_color(if opaque { png::ColorType::Rgb } else { png::ColorType::Rgba });
        enc.set_depth(png::BitDepth::Eight);
        enc.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
        enc.set_compression(png::Compression::Balanced);
        let ppm = (72.0 * self.scale / 0.0254).round() as u32;
        enc.set_pixel_dims(Some(png::PixelDimensions { xppu: ppm, yppu: ppm, unit: png::Unit::Meter }));
        let mut w = enc.write_header().map_err(io::Error::other)?;
        let pixels: Vec<u8> = if opaque {
            self.to_rgb()
        } else {
            self.data
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|p| {
                    let c = unpremultiply([p[0], p[1], p[2], p[3]]);
                    [c.r, c.g, c.b, c.a]
                })
                .collect()
        };
        w.write_image_data(&pixels).map_err(io::Error::other)?;
        w.finish().map_err(io::Error::other)?;
        Ok(out)
    }

    /// Packed RGB, composited on white.
    fn to_rgb(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.width * self.height * 3);
        for p in self.data.as_chunks::<4>().0 {
            let white = 255 - p[3];
            out.extend_from_slice(&[p[0] + white, p[1] + white, p[2] + white]);
        }
        out
    }
}

fn unpremultiply([r, g, b, a]: [u8; 4]) -> Color {
    if a == 0 || a == 255 {
        return Color { r, g, b, a };
    }
    let u = |v: u8| ((v as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8;
    Color { r: u(r), g: u(g), b: u(b), a }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checker(w: usize, h: usize) -> Bitmap {
        let mut b = Bitmap::new(w, h, 2.0);
        for y in 0..h {
            for x in 0..w {
                b.set_pixel(x, y, if (x + y) % 2 == 0 { Color::WHITE } else { Color::BLACK });
            }
        }
        b
    }

    fn decode(bytes: &[u8]) -> Bitmap {
        let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
        dec.set_transformations(png::Transformations::ALPHA);
        let mut r = dec.read_info().unwrap();
        let mut data = vec![0; r.output_buffer_size().unwrap()];
        let info = r.next_frame(&mut data).unwrap();
        for p in data.as_chunks_mut::<4>().0.iter_mut().filter(|p| p[3] < 255) {
            for c in 0..3 {
                p[c] = ((p[c] as u32 * p[3] as u32 + 127) / 255) as u8;
            }
        }
        let ppm = r.info().pixel_dims.unwrap().xppu as f64;
        Bitmap::from_rgba(info.width as usize, info.height as usize, (ppm * 0.0254 / 72.0).round(), data)
    }

    #[test]
    fn png_round_trip_keeps_pixels_and_dpi() {
        let b = checker(37, 23);
        assert_eq!(decode(&b.to_png().unwrap()), b);
    }

    #[test]
    fn png_round_trip_keeps_transparency() {
        let mut b = checker(4, 4);
        b.set_pixel(1, 1, Color { r: 200, g: 100, b: 50, a: 128 });
        b.set_pixel(2, 2, Color::default());
        let back = decode(&b.to_png().unwrap());
        for (a, b) in b.data().iter().zip(back.data()) {
            assert!(a.abs_diff(*b) <= 1);
        }
        assert_eq!(back.pixel(2, 2).unwrap().a, 0);
    }

    #[test]
    fn clip_keeps_only_the_overlap() {
        let b = checker(10, 10);
        assert_eq!(b.clip(&crate::geometry::rect(-5.0, 8.0, 8.0, 50.0)), Some(IRect { x: 0, y: 8, w: 3, h: 2 }));
        assert_eq!(b.clip(&crate::geometry::rect(20.0, 0.0, 5.0, 5.0)), None);
    }

    #[test]
    fn pixelating_removes_all_detail() {
        // A one-pixel checkerboard averages to flat grey, so nothing of the
        // pattern may survive.
        let b = checker(64, 64);
        let out = b.pixelated(b.clip(&b.bounds()).unwrap());
        assert!(out.data().as_chunks::<4>().0.iter().all(|p| p[0].abs_diff(128) <= 1 && p[3] == 255));
    }
}
