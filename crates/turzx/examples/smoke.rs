//! Hardware smoke test: open the screen, show a few colours, pulse the brightness.
//!
//! ```sh
//! cargo run --release -p turzx --example smoke [-- PORT] [--flip]
//! ```
//! PORT defaults to auto-detection (`/dev/turzx`, then a USB scan). `--flip` uses reverse
//! landscape for a screen mounted upside down. Uses only the public `turzx` API.

use std::thread::sleep;
use std::time::{Duration, Instant};

use turzx::port::Selector;
use turzx::{Canvas, Display, Font, HAlign, Orientation, Rect, RevA, Rgb, VAlign};

// Any TTF will do; borrow the app's bundled font so the example needs no extra files.
const FONT: &[u8] = include_bytes!("../../claude-turzx/assets/fonts/JetBrainsMono-Bold.ttf");

const BG: Rgb = Rgb::hex("#0B0D10");
const COLOURS: [(&str, Rgb); 4] = [
    ("WORKING", Rgb::hex("#4C9AFF")),
    ("PERMISSION", Rgb::hex("#FF5C5C")),
    ("YOUR TURN", Rgb::hex("#FFB020")),
    ("IDLE", Rgb::hex("#6B7280")),
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut port = Selector::Auto;
    let mut orientation = Orientation::Landscape;
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--flip" => orientation = Orientation::ReverseLandscape,
            p => port = Selector::parse(p),
        }
    }
    let font = Font::from_static(FONT)?;

    let mut screen = RevA::new(port, orientation);
    let t = Instant::now();
    screen.open()?;
    let (w, h) = screen.size();
    println!(
        "opened {} in {:.2}s: {:?}, {w}x{h}",
        screen
            .port()
            .map(|p| p.display().to_string())
            .unwrap_or_default(),
        t.elapsed().as_secs_f32(),
        screen.sub_revision().unwrap()
    );

    let blank = Canvas::new(w, h, BG);
    let t = Instant::now();
    screen.show(&blank, blank.bounds())?;
    println!("full frame: {:.2}s", t.elapsed().as_secs_f32());

    for (label, colour) in COLOURS {
        let mut c = Canvas::new(w, h, colour);
        c.text(
            &font,
            36.0,
            w as f32 / 2.0,
            h as f32 / 2.0,
            HAlign::Center,
            VAlign::Middle,
            label,
            BG,
        );
        screen.show(&c, c.bounds())?;
        sleep(Duration::from_millis(800));
    }

    let strip = Canvas::new(w, h, COLOURS[0].1);
    let t = Instant::now();
    for _ in 0..20 {
        screen.show(&strip, Rect::new(0, 0, w, 3))?;
    }
    println!(
        "{w}x3 strip: {:.1} ms",
        t.elapsed().as_secs_f32() / 20.0 * 1000.0
    );

    for level in [100, 35, 100, 35, 100, 60] {
        screen.set_brightness(level)?;
        sleep(Duration::from_millis(500));
    }
    screen.show(&blank, blank.bounds())?;
    screen.close();
    println!("ok");
    Ok(())
}
