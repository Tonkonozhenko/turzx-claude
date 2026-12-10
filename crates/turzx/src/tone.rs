//! Panel colour correction, applied when pixels are converted to RGB565 for upload.

use crate::canvas::Rgb;

/// Fixed-point scale of the saturation factor.
const ONE: i32 = 256;

/// Saturation boost for panels that show colour less saturated than a monitor.
///
/// Each pixel is pushed away from its own grey (Rec. 709 luma) by the factor:
/// `c' = y + s · (c − y)`, clamped to 0..=255. Greys, black and white stay unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tone {
    /// Saturation factor × 256; 256 = unchanged.
    sat: i32,
}

impl Default for Tone {
    fn default() -> Tone {
        Tone::neutral()
    }
}

impl Tone {
    /// No correction: plain truncation to RGB565.
    pub const fn neutral() -> Tone {
        Tone { sat: ONE }
    }

    /// Multiply saturation by `factor` (`1.0` = [`Tone::neutral`]; clamped to 0..=4).
    pub fn saturation(factor: f32) -> Tone {
        let f = if factor.is_finite() {
            factor.clamp(0.0, 4.0)
        } else {
            1.0
        };
        Tone {
            sat: (f * ONE as f32).round() as i32,
        }
    }

    /// The colour as sent to the panel.
    pub fn apply(self, c: Rgb) -> Rgb {
        if self.sat == ONE {
            return c;
        }
        let (r, g, b) = (i32::from(c.0), i32::from(c.1), i32::from(c.2));
        // Rec. 709 luma, weights × 65536
        let y = (13933 * r + 46871 * g + 4732 * b + 32768) >> 16;
        let ch = |v: i32| (y + ((v - y) * self.sat + ONE / 2).div_euclid(ONE)).clamp(0, 255) as u8;
        Rgb(ch(r), ch(g), ch(b))
    }

    /// RGB565 value of `c` after correction.
    pub fn rgb565(self, c: Rgb) -> u16 {
        self.apply(c).rgb565()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neutral_is_truncation() {
        let t = Tone::neutral();
        for v in 0..=255u8 {
            for c in [
                Rgb(v, 0, 0),
                Rgb(0, v, 0),
                Rgb(0, 0, v),
                Rgb(v, 255 - v, v / 2),
            ] {
                assert_eq!(t.rgb565(c), c.rgb565());
            }
        }
        assert_eq!(Tone::saturation(1.0), t);
    }

    #[test]
    fn greys_are_unchanged() {
        let t = Tone::saturation(1.6);
        for v in 0..=255u8 {
            assert_eq!(t.apply(Rgb(v, v, v)), Rgb(v, v, v));
        }
    }

    #[test]
    fn boost_deepens_colour() {
        // #D97757: red rises, green and blue fall, so the coral moves away from grey
        let c = Tone::saturation(1.4).apply(Rgb::hex("#D97757"));
        assert!(c.0 > 0xD9 && c.1 < 0x77 && c.2 < 0x57, "{c:?}");
        // already saturated channels clamp instead of wrapping
        assert_eq!(Tone::saturation(2.0).apply(Rgb(255, 0, 0)), Rgb(255, 0, 0));
    }
}
