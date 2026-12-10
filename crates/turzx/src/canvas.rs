use std::fs::File;
use std::io::{self, BufWriter};
use std::path::Path;

use crate::tone::Tone;
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Stroke, Transform};

/// An opaque RGB colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    /// Parse `#RRGGBB` (the `#` is optional). Panics on malformed input; meant for constants.
    pub const fn hex(s: &str) -> Rgb {
        const fn nib(c: u8) -> u8 {
            match c {
                b'0'..=b'9' => c - b'0',
                b'a'..=b'f' => c - b'a' + 10,
                b'A'..=b'F' => c - b'A' + 10,
                _ => panic!("bad hex digit"),
            }
        }
        let b = s.as_bytes();
        let o = if b[0] == b'#' { 1 } else { 0 };
        assert!(b.len() == o + 6, "expected #RRGGBB");
        Rgb(
            nib(b[o]) * 16 + nib(b[o + 1]),
            nib(b[o + 2]) * 16 + nib(b[o + 3]),
            nib(b[o + 4]) * 16 + nib(b[o + 5]),
        )
    }

    /// Blend `self` over `under` with opacity `t` (0..=1), rounding like the reference design.
    pub fn mix(self, under: Rgb, t: f32) -> Rgb {
        let m = |a: u8, b: u8| (f32::from(a) * t + f32::from(b) * (1.0 - t)).round() as u8;
        Rgb(m(self.0, under.0), m(self.1, under.1), m(self.2, under.2))
    }

    /// RGB565 value (5-6-5 bits, high bits of each channel).
    pub fn rgb565(self) -> u16 {
        (u16::from(self.0 >> 3) << 11) | (u16::from(self.1 >> 2) << 5) | u16::from(self.2 >> 3)
    }

    fn paint(self) -> Paint<'static> {
        let mut p = Paint::default();
        p.set_color_rgba8(self.0, self.1, self.2, 255);
        p.anti_alias = true;
        p
    }
}

/// Pixel rectangle with exclusive ends: `x0..x1`, `y0..y1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rect {
    pub x0: u32,
    pub y0: u32,
    pub x1: u32,
    pub y1: u32,
}

impl Rect {
    pub const fn new(x0: u32, y0: u32, x1: u32, y1: u32) -> Rect {
        Rect { x0, y0, x1, y1 }
    }
    pub fn width(&self) -> u32 {
        self.x1.saturating_sub(self.x0)
    }
    pub fn height(&self) -> u32 {
        self.y1.saturating_sub(self.y0)
    }
    pub fn area(&self) -> u64 {
        u64::from(self.width()) * u64::from(self.height())
    }
    pub fn is_empty(&self) -> bool {
        self.width() == 0 || self.height() == 0
    }
    /// True when `self` lies completely inside `outer`.
    pub fn within(&self, outer: &Rect) -> bool {
        self.x0 >= outer.x0 && self.y0 >= outer.y0 && self.x1 <= outer.x1 && self.y1 <= outer.y1
    }
}

/// An opaque RGB frame buffer with anti-aliased drawing.
///
/// Shape coordinates are `f32` pixel edges with exclusive ends: `fill_rect(0.0, 0.0, 2.0, 1.0, c)`
/// fills exactly the pixels (0,0) and (1,0).
#[derive(Clone)]
pub struct Canvas {
    pub(crate) pixmap: Pixmap,
}

impl std::fmt::Debug for Canvas {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Canvas({}x{})", self.width(), self.height())
    }
}

impl PartialEq for Canvas {
    fn eq(&self, other: &Canvas) -> bool {
        self.pixmap.width() == other.pixmap.width()
            && self.pixmap.height() == other.pixmap.height()
            && self.pixmap.data() == other.pixmap.data()
    }
}

impl Canvas {
    /// New canvas filled with `bg`. Panics on a zero size.
    pub fn new(width: u32, height: u32, bg: Rgb) -> Canvas {
        let mut pixmap = Pixmap::new(width, height).expect("canvas size must be non-zero");
        pixmap.fill(tiny_skia::Color::from_rgba8(bg.0, bg.1, bg.2, 255));
        Canvas { pixmap }
    }

    pub fn width(&self) -> u32 {
        self.pixmap.width()
    }
    pub fn height(&self) -> u32 {
        self.pixmap.height()
    }
    pub fn bounds(&self) -> Rect {
        Rect::new(0, 0, self.width(), self.height())
    }

    pub fn pixel(&self, x: u32, y: u32) -> Rgb {
        let i = ((y * self.width() + x) * 4) as usize;
        let d = self.pixmap.data();
        Rgb(d[i], d[i + 1], d[i + 2])
    }

    /// Row-major RGB triples, one per pixel.
    pub fn rgb_bytes(&self) -> Vec<u8> {
        self.pixmap
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect()
    }

    pub(crate) fn blend(&mut self, x: i32, y: i32, c: Rgb, alpha: f32) {
        if x < 0 || y < 0 || x as u32 >= self.width() || y as u32 >= self.height() || alpha <= 0.0 {
            return;
        }
        let a = alpha.min(1.0);
        let i = ((y as u32 * self.width() + x as u32) * 4) as usize;
        let d = self.pixmap.data_mut();
        for (k, v) in [c.0, c.1, c.2].into_iter().enumerate() {
            let under = f32::from(d[i + k]);
            d[i + k] = (f32::from(v) * a + under * (1.0 - a)).round() as u8;
        }
    }

    pub fn fill(&mut self, c: Rgb) {
        self.pixmap
            .fill(tiny_skia::Color::from_rgba8(c.0, c.1, c.2, 255));
    }

    pub fn fill_rect(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, c: Rgb) {
        if let Some(r) = tiny_skia::Rect::from_ltrb(x0, y0, x1, y1) {
            self.pixmap
                .fill_rect(r, &c.paint(), Transform::identity(), None);
        }
    }

    /// Rectangle outline of stroke `width`, drawn inside the box.
    pub fn stroke_rect(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, c: Rgb) {
        self.fill_rect(x0, y0, x1, y0 + width, c);
        self.fill_rect(x0, y1 - width, x1, y1, c);
        self.fill_rect(x0, y0 + width, x0 + width, y1 - width, c);
        self.fill_rect(x1 - width, y0 + width, x1, y1 - width, c);
    }

    fn round_rect_path(x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> Option<tiny_skia::Path> {
        let r = r.min((x1 - x0) / 2.0).min((y1 - y0) / 2.0).max(0.0);
        // circular arc approximation with cubic Béziers
        let k = 0.552_284_8 * r;
        let mut pb = PathBuilder::new();
        pb.move_to(x0 + r, y0);
        pb.line_to(x1 - r, y0);
        pb.cubic_to(x1 - r + k, y0, x1, y0 + r - k, x1, y0 + r);
        pb.line_to(x1, y1 - r);
        pb.cubic_to(x1, y1 - r + k, x1 - r + k, y1, x1 - r, y1);
        pb.line_to(x0 + r, y1);
        pb.cubic_to(x0 + r - k, y1, x0, y1 - r + k, x0, y1 - r);
        pb.line_to(x0, y0 + r);
        pb.cubic_to(x0, y0 + r - k, x0 + r - k, y0, x0 + r, y0);
        pb.close();
        pb.finish()
    }

    pub fn fill_rounded_rect(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, radius: f32, c: Rgb) {
        if let Some(p) = Self::round_rect_path(x0, y0, x1, y1, radius) {
            self.pixmap.fill_path(
                &p,
                &c.paint(),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }

    /// Rounded outline of stroke `width`, drawn inside the box.
    #[allow(clippy::too_many_arguments)]
    pub fn stroke_rounded_rect(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        radius: f32,
        width: f32,
        c: Rgb,
    ) {
        let h = width / 2.0;
        if let Some(p) =
            Self::round_rect_path(x0 + h, y0 + h, x1 - h, y1 - h, (radius - h).max(0.0))
        {
            let stroke = Stroke {
                width,
                ..Stroke::default()
            };
            self.pixmap
                .stroke_path(&p, &c.paint(), &stroke, Transform::identity(), None);
        }
    }

    /// Ellipse inscribed in the box.
    pub fn fill_ellipse(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, c: Rgb) {
        if let Some(r) = tiny_skia::Rect::from_ltrb(x0, y0, x1, y1)
            && let Some(p) = PathBuilder::from_oval(r)
        {
            self.pixmap.fill_path(
                &p,
                &c.paint(),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }

    /// Copy `src` with its top-left corner at `(x, y)`, clipped to this canvas.
    pub fn blit(&mut self, src: &Canvas, x: u32, y: u32) {
        self.pixmap.draw_pixmap(
            x as i32,
            y as i32,
            src.pixmap.as_ref(),
            &tiny_skia::PixmapPaint::default(),
            Transform::identity(),
            None,
        );
    }

    /// Copy the pixels of `r` from `src` to the same position here (clipped to both canvases).
    pub fn copy_rect(&mut self, src: &Canvas, r: Rect) {
        let r = clip(clip(r, self.bounds()), src.bounds());
        if r.is_empty() {
            return;
        }
        let (dw, sw) = (self.width() as usize, src.width() as usize);
        let (x0, x1) = (r.x0 as usize * 4, r.x1 as usize * 4);
        let from = src.pixmap.data();
        let to = self.pixmap.data_mut();
        for y in r.y0 as usize..r.y1 as usize {
            to[y * dw * 4 + x0..y * dw * 4 + x1]
                .copy_from_slice(&from[y * sw * 4 + x0..y * sw * 4 + x1]);
        }
    }

    /// A copy of `r` (clipped to the canvas) as its own canvas.
    pub fn crop(&self, r: Rect) -> Canvas {
        let r = clip(r, self.bounds());
        let mut out = Canvas::new(r.width().max(1), r.height().max(1), Rgb(0, 0, 0));
        out.pixmap.draw_pixmap(
            -(r.x0 as i32),
            -(r.y0 as i32),
            self.pixmap.as_ref(),
            &tiny_skia::PixmapPaint::default(),
            Transform::identity(),
            None,
        );
        out
    }

    /// Pixels of `r` (clipped to the canvas) as RGB565 little-endian, row by row.
    pub fn rgb565_le(&self, r: Rect) -> Vec<u8> {
        self.rgb565_le_with(&Tone::neutral(), r)
    }

    /// Like [`Canvas::rgb565_le`], with every pixel passed through the panel tone correction.
    pub fn rgb565_le_with(&self, tone: &Tone, r: Rect) -> Vec<u8> {
        let r = clip(r, self.bounds());
        let mut out = Vec::with_capacity(r.area() as usize * 2);
        for y in r.y0..r.y1 {
            for x in r.x0..r.x1 {
                out.extend_from_slice(&tone.rgb565(self.pixel(x, y)).to_le_bytes());
            }
        }
        out
    }

    pub fn save_png(&self, path: impl AsRef<Path>) -> io::Result<()> {
        let path = path.as_ref();
        let tmp = path.with_extension("png.tmp");
        {
            let w = BufWriter::new(File::create(&tmp)?);
            let mut enc = png::Encoder::new(w, self.width(), self.height());
            enc.set_color(png::ColorType::Rgb);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().map_err(io::Error::other)?;
            writer
                .write_image_data(&self.rgb_bytes())
                .map_err(io::Error::other)?;
        }
        std::fs::rename(tmp, path)
    }

    /// Load an 8-bit RGB or RGBA PNG (alpha is ignored).
    pub fn load_png(path: impl AsRef<Path>) -> io::Result<Canvas> {
        let dec = png::Decoder::new(io::BufReader::new(File::open(path)?));
        let mut reader = dec.read_info().map_err(io::Error::other)?;
        let size = reader
            .output_buffer_size()
            .ok_or_else(|| io::Error::other("png too large"))?;
        let mut buf = vec![0; size];
        let info = reader.next_frame(&mut buf).map_err(io::Error::other)?;
        let step = match (info.color_type, info.bit_depth) {
            (png::ColorType::Rgb, png::BitDepth::Eight) => 3,
            (png::ColorType::Rgba, png::BitDepth::Eight) => 4,
            other => {
                return Err(io::Error::other(format!(
                    "unsupported png format {other:?}"
                )));
            }
        };
        let mut c = Canvas::new(info.width, info.height, Rgb(0, 0, 0));
        for (dst, src) in c
            .pixmap
            .data_mut()
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(buf.chunks_exact(step))
        {
            dst[..3].copy_from_slice(&src[..3]);
            dst[3] = 255;
        }
        Ok(c)
    }
}

pub(crate) fn clip(r: Rect, b: Rect) -> Rect {
    let x0 = r.x0.clamp(b.x0, b.x1);
    let y0 = r.y0.clamp(b.y0, b.y1);
    Rect::new(x0, y0, r.x1.clamp(x0, b.x1), r.y1.clamp(y0, b.y1))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BG: Rgb = Rgb(0, 0, 0);
    const FG: Rgb = Rgb(200, 100, 50);

    #[test]
    fn rect_fills_exact_pixels() {
        let mut c = Canvas::new(4, 4, BG);
        c.fill_rect(1.0, 1.0, 3.0, 2.0, FG);
        assert_eq!(c.pixel(1, 1), FG);
        assert_eq!(c.pixel(2, 1), FG);
        assert_eq!(c.pixel(3, 1), BG);
        assert_eq!(c.pixel(1, 2), BG);
    }

    #[test]
    fn copy_rect_copies_only_the_rect() {
        let mut src = Canvas::new(6, 5, BG);
        src.fill(FG);
        let mut dst = Canvas::new(6, 5, BG);
        dst.copy_rect(&src, Rect::new(2, 1, 4, 3));
        let mut want = Canvas::new(6, 5, BG);
        want.blit(&src.crop(Rect::new(2, 1, 4, 3)), 2, 1);
        assert!(dst == want);
        assert_eq!((dst.pixel(2, 1), dst.pixel(3, 2)), (FG, FG));
        assert_eq!((dst.pixel(4, 1), dst.pixel(2, 3)), (BG, BG));
        dst.copy_rect(&src, Rect::new(4, 3, 10, 10)); // clipped
        assert_eq!(dst.pixel(5, 4), FG);
    }

    #[test]
    fn rounded_rect_leaves_corners_untouched() {
        let mut c = Canvas::new(40, 30, BG);
        c.fill_rounded_rect(0.0, 0.0, 40.0, 30.0, 9.0, FG);
        for (x, y) in [(0, 0), (39, 0), (0, 29), (39, 29)] {
            assert_eq!(c.pixel(x, y), BG, "corner {x},{y}");
        }
        assert_eq!(c.pixel(20, 15), FG);
        assert_eq!(c.pixel(20, 0), FG);
    }

    #[test]
    fn stroke_rounded_rect_stays_inside_box() {
        let mut c = Canvas::new(40, 30, BG);
        c.stroke_rounded_rect(5.0, 5.0, 35.0, 25.0, 9.0, 2.0, FG);
        assert_eq!(c.pixel(20, 5), FG);
        assert_eq!(c.pixel(20, 6), FG);
        assert_eq!(c.pixel(20, 4), BG);
        assert_eq!(c.pixel(20, 7), BG);
        assert_eq!(c.pixel(20, 15), BG);
    }

    #[test]
    fn hex_mix_and_rgb565() {
        assert_eq!(Rgb::hex("#4C9AFF"), Rgb(0x4C, 0x9A, 0xFF));
        assert_eq!(Rgb(255, 255, 255).mix(Rgb(0, 0, 0), 0.2), Rgb(51, 51, 51));
        assert_eq!(Rgb(255, 0, 0).rgb565(), 0xF800);
        assert_eq!(Rgb(0, 255, 0).rgb565(), 0x07E0);
        assert_eq!(Rgb(0, 0, 255).rgb565(), 0x001F);
    }

    #[test]
    fn rgb565_le_of_rect() {
        let mut c = Canvas::new(3, 2, BG);
        c.fill_rect(1.0, 0.0, 2.0, 1.0, Rgb(255, 0, 0));
        assert_eq!(
            c.rgb565_le(Rect::new(1, 0, 3, 1)),
            vec![0x00, 0xF8, 0x00, 0x00]
        );
        assert_eq!(c.rgb565_le(Rect::new(0, 0, 9, 9)).len(), 3 * 2 * 2); // clipped
    }

    #[test]
    fn png_roundtrip_and_crop() {
        let mut c = Canvas::new(5, 4, BG);
        c.fill_rect(2.0, 1.0, 4.0, 3.0, FG);
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.png");
        c.save_png(&p).unwrap();
        assert_eq!(Canvas::load_png(&p).unwrap(), c);
        let part = c.crop(Rect::new(2, 1, 4, 3));
        assert_eq!((part.width(), part.height()), (2, 2));
        assert_eq!(part.pixel(0, 0), FG);
        let mut d = Canvas::new(5, 4, BG);
        d.blit(&part, 2, 1);
        assert_eq!(d, c);
    }
}
