//! Dirty rectangles between two frames.
//!
//! The frame is split into tiles; inside each changed tile only the bounding box of changed
//! pixels is kept, then horizontally adjacent boxes in the same tile row with the same vertical
//! extent are merged. A thin border toggling therefore costs a few strips, not a full frame.

use crate::{Canvas, Rect};

/// Default tile edge in pixels.
pub const TILE: u32 = 32;

/// Regions of `cur` that differ from `prev`; the whole frame when there is no comparable `prev`.
pub fn dirty_rects(prev: Option<&Canvas>, cur: &Canvas, tile: u32) -> Vec<Rect> {
    let (w, h) = (cur.width(), cur.height());
    let Some(prev) = prev.filter(|p| p.width() == w && p.height() == h) else {
        return vec![cur.bounds()];
    };
    let (a, b) = (prev.pixmap.data(), cur.pixmap.data());
    if a == b {
        return Vec::new();
    }
    let changed = |x: u32, y: u32| {
        let i = ((y * w + x) * 4) as usize;
        a[i..i + 3] != b[i..i + 3]
    };
    let mut rects = Vec::new();
    for ty in (0..h).step_by(tile as usize) {
        let mut row: Vec<Rect> = Vec::new();
        for tx in (0..w).step_by(tile as usize) {
            let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
            for y in ty..(ty + tile).min(h) {
                for x in tx..(tx + tile).min(w) {
                    if changed(x, y) {
                        x0 = x0.min(x);
                        y0 = y0.min(y);
                        x1 = x1.max(x + 1);
                        y1 = y1.max(y + 1);
                    }
                }
            }
            if x0 == u32::MAX {
                continue;
            }
            let r = Rect::new(x0, y0, x1, y1);
            match row.last_mut() {
                Some(last) if last.x1 == tx && r.x0 == tx && last.y0 == r.y0 && last.y1 == r.y1 => {
                    last.x1 = r.x1;
                }
                _ => row.push(r),
            }
        }
        rects.extend(row);
    }
    rects
}

/// Total pixel area of `rects`.
pub fn area(rects: &[Rect]) -> u64 {
    rects.iter().map(Rect::area).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Rgb;

    const BG: Rgb = Rgb(11, 13, 16);

    #[test]
    fn first_frame_is_full_and_identical_frames_are_clean() {
        let a = Canvas::new(480, 320, BG);
        assert_eq!(dirty_rects(None, &a, TILE), vec![Rect::new(0, 0, 480, 320)]);
        assert_eq!(dirty_rects(Some(&a), &a.clone(), TILE), vec![]);
        let small = Canvas::new(10, 10, BG);
        assert_eq!(
            dirty_rects(Some(&small), &a, TILE),
            vec![Rect::new(0, 0, 480, 320)]
        );
    }

    #[test]
    fn change_in_header_band_stays_in_header() {
        // stand-in for "clock-only change": the app-level version lives in turzx-claude
        let a = Canvas::new(480, 320, BG);
        let mut b = a.clone();
        b.fill_rect(400.0, 5.0, 468.0, 26.0, Rgb(232, 234, 237));
        let header = Rect::new(0, 0, 480, 31);
        let rects = dirty_rects(Some(&a), &b, TILE);
        assert!(!rects.is_empty());
        assert!(rects.iter().all(|r| r.within(&header)), "{rects:?}");
        assert_eq!(area(&rects), 68 * 21);
    }

    #[test]
    fn frame_border_is_cheap_and_merged() {
        let a = Canvas::new(480, 320, BG);
        let mut b = a.clone();
        b.stroke_rect(0.0, 0.0, 480.0, 320.0, 3.0, Rgb(255, 92, 92));
        let rects = dirty_rects(Some(&a), &b, TILE);
        assert!(area(&rects) < (480 * 320) as u64 * 15 / 100);
        // the top edge between the corner tiles is merged into one 3 px strip
        assert!(rects.contains(&Rect::new(32, 0, 448, 3)), "{rects:?}");
    }
}
