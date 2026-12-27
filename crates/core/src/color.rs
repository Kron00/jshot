//! sRGB colours.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

pub const fn rgb(hex: u32) -> Color {
    Color { r: (hex >> 16) as u8, g: (hex >> 8) as u8, b: hex as u8, a: 255 }
}

impl Color {
    pub const WHITE: Color = rgb(0xffffff);
    pub const BLACK: Color = rgb(0x000000);

    pub fn with_alpha(self, a: f64) -> Color {
        Color { a: (a.clamp(0.0, 1.0) * 255.0).round() as u8, ..self }
    }

    /// WCAG relative luminance, 0 to 1.
    pub fn luminance(self) -> f64 {
        let lin = |c: u8| {
            let c = c as f64 / 255.0;
            if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * lin(self.r) + 0.7152 * lin(self.g) + 0.0722 * lin(self.b)
    }

    /// A shadow that sets text of this colour off from what is behind it.
    pub fn shadow(self) -> Color {
        if self.luminance() < 0.05 { Color::WHITE.with_alpha(0.7) } else { Color::BLACK.with_alpha(0.35) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_dark_text_gets_a_light_shadow() {
        assert_eq!(Color::BLACK.shadow().r, 255);
        for c in [Color::WHITE, rgb(0xff3b30), rgb(0x007aff)] {
            assert_eq!(c.shadow().r, 0);
        }
    }
}
