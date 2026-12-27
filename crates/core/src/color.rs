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

    /// Black or white, whichever reads better on this colour.
    pub fn ink(self) -> Color {
        // White is preferred until contrast clearly favours black: white digits on
        // red or blue look right even where the raw ratio is a near tie.
        if self.luminance() > 0.40 { rgb(0x111111) } else { Color::WHITE }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ink_is_readable() {
        assert_eq!(rgb(0xffcc00).ink(), rgb(0x111111));
        assert_eq!(rgb(0xff3b30).ink(), Color::WHITE);
        assert_eq!(rgb(0x007aff).ink(), Color::WHITE);
    }
}
