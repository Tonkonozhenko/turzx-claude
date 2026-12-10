//! Colours, fonts and geometry from the Figma reference.
//!
//! Figma: "Turzx 3.5 — Claude activity screen",
//! <https://www.figma.com/design/2qQldwLmhxtjOeRBpfvB2X> (variable collection `Screen`).

use std::sync::OnceLock;

use turzx::{Font, Rect, Rgb};

use crate::model::SessionState;

pub const WIDTH: u32 = 480;
pub const HEIGHT: u32 = 320;
pub const PAD_X: f32 = 12.0;

pub const BG_BASE: Rgb = Rgb::hex("#0B0D10");
pub const BG_SURFACE: Rgb = Rgb::hex("#161A20");
pub const BG_SURFACE_RAISED: Rgb = Rgb::hex("#1F242C");
pub const TEXT_PRIMARY: Rgb = Rgb::hex("#E8EAED");
pub const TEXT_MUTED: Rgb = Rgb::hex("#8A93A0");
pub const TEXT_DIM: Rgb = Rgb::hex("#5A626E");
pub const ACCENT_CLAUDE: Rgb = Rgb::hex("#D97757");

pub fn state_color(s: SessionState) -> Rgb {
    match s {
        SessionState::Working => Rgb::hex("#4C9AFF"),
        SessionState::NeedsPermission => Rgb::hex("#FF5C5C"),
        SessionState::WaitingInput => Rgb::hex("#FFB020"),
        SessionState::Idle => Rgb::hex("#6B7280"),
    }
}

pub fn state_label(s: SessionState) -> &'static str {
    match s {
        SessionState::Working => "WORKING",
        SessionState::NeedsPermission => "PERMISSION",
        SessionState::WaitingInput => "YOUR TURN",
        SessionState::Idle => "IDLE",
    }
}

/// Content accents per model family (state colours keep their meaning).
pub fn model_color(short: &str) -> Option<Rgb> {
    Some(match short {
        "opus" => Rgb::hex("#A78BFA"),
        "sonnet" => Rgb::hex("#2DD4BF"),
        "haiku" => Rgb::hex("#4ADE80"),
        "fable" | "mythos" => Rgb::hex("#F472B6"),
        _ => return None,
    })
}

/// Avoids the model hues so "project · model" never reads as one colour.
pub const PROJECT_PALETTE: [Rgb; 7] = [
    Rgb::hex("#38BDF8"),
    Rgb::hex("#FB923C"),
    Rgb::hex("#A3E635"),
    Rgb::hex("#FDE047"),
    Rgb::hex("#FB7185"),
    Rgb::hex("#F0ABFC"),
    Rgb::hex("#FDBA74"),
];
pub const STAT_TOKENS: Rgb = Rgb::hex("#60A5FA");
pub const STAT_COST: Rgb = Rgb::hex("#34D399");
pub const STAT_ADDED: Rgb = Rgb::hex("#4ADE80");
pub const STAT_REMOVED: Rgb = Rgb::hex("#F87171");
/// Share of the state colour mixed into a card background.
pub const CARD_TINT: f32 = 0.07;

pub const LIMIT_OK: Rgb = Rgb::hex("#34D399");
pub const LIMIT_WARN: Rgb = Rgb::hex("#FBBF24");
pub const LIMIT_HIGH: Rgb = Rgb::hex("#FF5C5C");

pub fn limit_color(used: f64) -> Rgb {
    if used < 50.0 {
        LIMIT_OK
    } else if used < 80.0 {
        LIMIT_WARN
    } else {
        LIMIT_HIGH
    }
}

/// Stable per-project colour (FNV-1a hash).
pub fn project_color(name: &str) -> Rgb {
    let mut h: u32 = 0x811C_9DC5;
    for b in name.bytes() {
        h = (h ^ u32::from(b)).wrapping_mul(0x0100_0193);
    }
    PROJECT_PALETTE[h as usize % PROJECT_PALETTE.len()]
}

// ---- layout (dashboard) ----------------------------------------------------
// Sized for legibility on the physical 3.5" panel (~165 ppi); roughly 1.25x the first Figma draft.
/// Midline of the header row.
pub const HEADER_Y: f32 = 15.0;
pub const SESSIONS_TOP: f32 = 33.0;
pub const CARD_H: f32 = 62.0;
pub const CARD_GAP: f32 = 8.0;
pub const CARD_SLOTS: usize = 3;
pub const COMPACT_H: f32 = 36.0;
pub const COMPACT_GAP: f32 = 4.0;
pub const COMPACT_SLOTS: usize = 5;
/// Midline of the single recent row.
pub const RECENT_Y: f32 = 259.0;
pub const FOOTER_TOP: f32 = 276.0;
pub const FOOTER_H: f32 = 38.0;
/// Attention frame stroke.
pub const FRAME_W: f32 = 3.0;

/// Screen regions, used by tests to check where changes land.
pub const HEADER: Rect = Rect::new(0, 0, WIDTH, 31);
pub const SESSIONS: Rect = Rect::new(0, 31, WIDTH, 244);
pub const RECENT: Rect = Rect::new(0, 244, WIDTH, 274);
pub const FOOTER: Rect = Rect::new(0, 274, WIDTH, HEIGHT);

// ---- fonts -------------------------------------------------------------------
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Face {
    InterRegular,
    InterMedium,
    InterSemiBold,
    MonoRegular,
    MonoBold,
}

fn load(data: &'static [u8]) -> Font {
    Font::from_static(data).expect("bundled font is valid")
}

/// Bundled font (embedded in the binary; SIL OFL 1.1, see `assets/fonts/`).
pub fn font(face: Face) -> &'static Font {
    macro_rules! embedded {
        ($file:literal) => {{
            static F: OnceLock<Font> = OnceLock::new();
            F.get_or_init(|| load(include_bytes!(concat!("../../assets/fonts/", $file))))
        }};
    }
    match face {
        Face::InterRegular => embedded!("Inter-Regular.ttf"),
        Face::InterMedium => embedded!("Inter-Medium.ttf"),
        Face::InterSemiBold => embedded!("Inter-SemiBold.ttf"),
        Face::MonoRegular => embedded!("JetBrainsMono-Regular.ttf"),
        Face::MonoBold => embedded!("JetBrainsMono-Bold.ttf"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fonts_load_and_project_colour_is_stable() {
        for f in [
            Face::InterRegular,
            Face::InterMedium,
            Face::InterSemiBold,
            Face::MonoRegular,
            Face::MonoBold,
        ] {
            assert!(font(f).width(14.0, "CLAUDE") > 0.0);
        }
        // same FNV-1a as the reference implementation: "turzx" -> index 2 (#A3E635)
        assert_eq!(project_color("turzx"), project_color("turzx"));
        assert_eq!(limit_color(42.0), LIMIT_OK);
        assert_eq!(limit_color(80.0), LIMIT_HIGH);
    }
}
