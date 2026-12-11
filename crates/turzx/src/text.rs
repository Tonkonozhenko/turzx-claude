use std::sync::Arc;

use ab_glyph::{Font as _, FontArc, GlyphId, PxScale, ScaleFont as _, point};

use crate::{Canvas, Rgb};

/// Horizontal anchor of a text run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HAlign {
    Left,
    Center,
    Right,
}

/// Vertical anchor of a text run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VAlign {
    /// `y` is the ascender line.
    Top,
    /// `y` is halfway between ascender and descender (centres a line of text on `y`).
    Middle,
    /// `y` is the baseline.
    Baseline,
}

#[derive(Clone)]
enum Data {
    Static(&'static [u8]),
    Owned(Arc<Vec<u8>>),
}

impl Data {
    fn bytes(&self) -> &[u8] {
        match self {
            Data::Static(b) => b,
            Data::Owned(v) => v,
        }
    }
}

/// A TrueType/OpenType font. Sizes are in pixels per em.
///
/// Text is shaped with HarfBuzz rules (`rustybuzz`: kerning, ligatures and contextual alternates
/// from the font's GPOS/GSUB tables) and rasterised with `ab_glyph`. Single line, left to right.
#[derive(Clone)]
pub struct Font {
    data: Data,
    glyphs: Arc<FontArc>,
    upem: f32,
}

impl std::fmt::Debug for Font {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Font")
    }
}

/// A shaped glyph: id and pen position in pixels relative to the run origin on the baseline.
struct Placed {
    id: GlyphId,
    x: f32,
    y: f32,
}

impl Font {
    fn new(data: Data) -> Result<Font, ab_glyph::InvalidFont> {
        let glyphs = match &data {
            Data::Static(b) => FontArc::try_from_slice(b)?,
            Data::Owned(v) => FontArc::try_from_vec(v.to_vec())?,
        };
        rustybuzz::Face::from_slice(data.bytes(), 0).ok_or(ab_glyph::InvalidFont)?;
        let upem = glyphs.units_per_em().unwrap_or(1000.0);
        Ok(Font {
            data,
            glyphs: Arc::new(glyphs),
            upem,
        })
    }

    pub fn from_bytes(data: Vec<u8>) -> Result<Font, ab_glyph::InvalidFont> {
        Font::new(Data::Owned(Arc::new(data)))
    }

    pub fn from_static(data: &'static [u8]) -> Result<Font, ab_glyph::InvalidFont> {
        Font::new(Data::Static(data))
    }

    fn scale(&self, size: f32) -> PxScale {
        PxScale::from(size * self.glyphs.height_unscaled() / self.upem)
    }

    /// Ascender above the baseline, in pixels.
    pub fn ascent(&self, size: f32) -> f32 {
        self.glyphs.as_scaled(self.scale(size)).ascent()
    }

    /// Descender below the baseline, in pixels (negative).
    pub fn descent(&self, size: f32) -> f32 {
        self.glyphs.as_scaled(self.scale(size)).descent()
    }

    /// Shaped glyphs and the total advance.
    fn layout(&self, size: f32, text: &str) -> (Vec<Placed>, f32) {
        if text.is_empty() {
            return (Vec::new(), 0.0);
        }
        let face =
            rustybuzz::Face::from_slice(self.data.bytes(), 0).expect("validated in Font::new");
        let mut buf = rustybuzz::UnicodeBuffer::new();
        buf.push_str(text);
        buf.set_direction(rustybuzz::Direction::LeftToRight);
        let shaped = rustybuzz::shape(&face, &[], buf);
        let k = size / self.upem;
        let mut pen = 0.0;
        let mut out = Vec::with_capacity(shaped.len());
        for (info, pos) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
            out.push(Placed {
                id: GlyphId(info.glyph_id as u16),
                x: pen + pos.x_offset as f32 * k,
                y: -(pos.y_offset as f32) * k,
            });
            pen += pos.x_advance as f32 * k;
        }
        (out, pen)
    }

    /// Advance width of `text` in pixels.
    pub fn width(&self, size: f32, text: &str) -> f32 {
        self.layout(size, text).1
    }

    /// `text` shortened with a trailing `…` so it fits `max_w` (unchanged if it already fits).
    pub fn truncate(&self, size: f32, text: &str, max_w: f32) -> String {
        if self.width(size, text) <= max_w {
            return text.to_string();
        }
        let chars: Vec<char> = text.chars().collect();
        let candidate = |n: usize| -> String {
            let mut s: String = chars[..n].iter().collect::<String>().trim_end().to_string();
            s.push('…');
            s
        };
        let (mut lo, mut hi) = (0usize, chars.len());
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            if self.width(size, &candidate(mid)) <= max_w {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        if lo == 0 {
            "…".to_string()
        } else {
            candidate(lo)
        }
    }
}

impl Canvas {
    /// Draw `text` anchored at `(x, y)`; returns its advance width.
    #[allow(clippy::too_many_arguments)]
    pub fn text(
        &mut self,
        font: &Font,
        size: f32,
        x: f32,
        y: f32,
        h: HAlign,
        v: VAlign,
        text: &str,
        color: Rgb,
    ) -> f32 {
        let (glyphs, width) = font.layout(size, text);
        let left = match h {
            HAlign::Left => x,
            HAlign::Center => x - width / 2.0,
            HAlign::Right => x - width,
        }
        .round();
        let baseline = match v {
            VAlign::Top => y + font.ascent(size),
            VAlign::Middle => y + (font.ascent(size) + font.descent(size)) / 2.0,
            VAlign::Baseline => y,
        }
        .round();
        let scale = font.scale(size);
        let f = &*font.glyphs;
        for g in &glyphs {
            let glyph =
                g.id.with_scale_and_position(scale, point(left + g.x, baseline + g.y));
            if let Some(outlined) = f.outline_glyph(glyph) {
                let b = outlined.px_bounds();
                outlined.draw(|px, py, coverage| {
                    self.blend(
                        b.min.x as i32 + px as i32,
                        b.min.y as i32 + py as i32,
                        color,
                        coverage,
                    );
                });
            }
        }
        width
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn font() -> Font {
        // Any TTF works; the app's Inter is the realistic case.
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../claude-turzx/assets/fonts/Inter-Regular.ttf"
        );
        Font::from_bytes(std::fs::read(path).unwrap()).unwrap()
    }

    #[test]
    fn kerning_comes_from_gpos() {
        // Inter kerns "AV" through GPOS only; the pair must be narrower than its letters apart.
        let f = font();
        assert!(f.width(40.0, "AV") < f.width(40.0, "A") + f.width(40.0, "V") - 1.0);
        assert_eq!(f.width(40.0, ""), 0.0);
    }

    #[test]
    fn truncate_fits_and_ends_with_ellipsis() {
        let f = font();
        let text = "Checkout API refactor and more";
        let max = f.width(16.0, text) / 2.0;
        let t = f.truncate(16.0, text, max);
        assert!(t.ends_with('…'));
        assert!(f.width(16.0, &t) <= max);
        assert!(!t.trim_end_matches('…').ends_with(' '));
        assert_eq!(f.truncate(16.0, "short", 1000.0), "short");
        assert_eq!(f.truncate(16.0, "short", 1.0), "…");
    }

    #[test]
    fn text_draws_inside_its_line() {
        let f = font();
        let mut c = Canvas::new(120, 40, Rgb(0, 0, 0));
        let w = c.text(
            &f,
            20.0,
            60.0,
            20.0,
            HAlign::Center,
            VAlign::Middle,
            "Hg",
            Rgb(255, 255, 255),
        );
        assert!(w > 0.0);
        let lit: Vec<(u32, u32)> = (0..40)
            .flat_map(|y| (0..120).map(move |x| (x, y)))
            .filter(|&(x, y)| c.pixel(x, y) != Rgb(0, 0, 0))
            .collect();
        assert!(!lit.is_empty());
        let (min_x, max_x) = (
            lit.iter().map(|p| p.0).min().unwrap(),
            lit.iter().map(|p| p.0).max().unwrap(),
        );
        assert!(min_x as f32 >= 60.0 - w / 2.0 - 2.0 && max_x as f32 <= 60.0 + w / 2.0 + 2.0);
        let (min_y, max_y) = (
            lit.iter().map(|p| p.1).min().unwrap(),
            lit.iter().map(|p| p.1).max().unwrap(),
        );
        assert!(
            min_y < 20 && max_y > 20,
            "line is centred on y=20: {min_y}..{max_y}"
        );
    }
}
