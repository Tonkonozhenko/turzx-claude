//! Panel colour calibration: the same swatches under several saturation boosts, side by side.
//!
//! ```sh
//! cargo run --release -p turzx --example tone [-- PORT] [--flip] [FACTOR...]
//! ```
//! Each column is labelled with its saturation factor; `1.0` is uncorrected. FACTORs replace the
//! default columns (1.0 1.2 1.4 1.6 1.8). Pick the
//! column whose colours match the app's rendered screenshots on a regular monitor. Press Enter
//! to clear the screen and exit. Uses only the public `turzx` API.

use std::io::BufRead;

use turzx::port::Selector;
use turzx::{Canvas, Display, Font, HAlign, Orientation, Rect, RevA, Rgb, Tone, VAlign};

// Any TTF will do; borrow the app's bundled font so the example needs no extra files.
const FONT: &[u8] = include_bytes!("../../claude-turzx/assets/fonts/JetBrainsMono-Bold.ttf");

const DEFAULT_FACTORS: [f32; 5] = [1.0, 1.2, 1.4, 1.6, 1.8];
const BG: Rgb = Rgb::hex("#0B0D10");
/// App colours: accent, model, project and stat hues, state colours, muted grey.
const SWATCHES: [Rgb; 8] = [
    Rgb::hex("#D97757"),
    Rgb::hex("#A78BFA"),
    Rgb::hex("#2DD4BF"),
    Rgb::hex("#34D399"),
    Rgb::hex("#4C9AFF"),
    Rgb::hex("#FF5C5C"),
    Rgb::hex("#FFB020"),
    Rgb::hex("#8A93A0"),
];
const RAMP_STEPS: u32 = 4;
const LABEL_H: u32 = 24;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut port = Selector::Auto;
    let mut orientation = Orientation::Landscape;
    let mut factors: Vec<f32> = Vec::new();
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--flip" => orientation = Orientation::ReverseLandscape,
            a => match a.parse::<f32>() {
                Ok(f) => factors.push(f),
                Err(_) => port = Selector::parse(a),
            },
        }
    }
    if factors.is_empty() {
        factors = DEFAULT_FACTORS.to_vec();
    }
    let font = Font::from_static(FONT)?;

    let mut screen = RevA::new(port, orientation);
    screen.open()?;
    let (w, h) = screen.size();

    let col_w = w / factors.len() as u32;
    let rows = SWATCHES.len() as u32 + RAMP_STEPS;
    let row_h = (h - LABEL_H) / rows;
    let mut frame = Canvas::new(w, h, BG);
    for i in 0..factors.len() as u32 {
        let x0 = (i * col_w) as f32;
        let x1 = x0 + col_w as f32 - 4.0;
        for r in 0..rows {
            let colour = match SWATCHES.get(r as usize) {
                Some(&c) => c,
                None => {
                    let v = ((r - SWATCHES.len() as u32) * 255 / (RAMP_STEPS - 1)) as u8;
                    Rgb(v, v, v)
                }
            };
            let y0 = (LABEL_H + r * row_h) as f32;
            frame.fill_rect(x0, y0, x1, y0 + row_h as f32, colour);
        }
    }
    for (i, g) in factors.iter().enumerate() {
        let label = if *g == 1.0 {
            "1.0 off".to_string()
        } else {
            format!("{g:.1}")
        };
        frame.text(
            &font,
            15.0,
            (i as u32 * col_w + col_w / 2) as f32,
            (LABEL_H / 2) as f32,
            HAlign::Center,
            VAlign::Middle,
            &label,
            Rgb(255, 255, 255),
        );
    }

    for (i, g) in factors.iter().enumerate() {
        let x0 = i as u32 * col_w;
        screen.set_tone(Tone::saturation(*g));
        screen.show(&frame, Rect::new(x0, 0, x0 + col_w, h))?;
    }
    println!("columns (saturation): {factors:?}; press Enter to exit");
    std::io::stdin().lock().read_line(&mut String::new())?;

    screen.set_tone(Tone::neutral());
    let blank = Canvas::new(w, h, BG);
    screen.show(&blank, blank.bounds())?;
    screen.close();
    Ok(())
}
