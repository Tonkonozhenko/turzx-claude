# Design

## Context

Frames go `Canvas` (8-bit sRGB) → `Canvas::rgb565_le` (truncation) → `RevA::show_many` → serial. Nothing else
touches colour. See proposal.md (Why) for the symptom.

Ruled out on the device (2026-12-10):
- Tone curve: a calibration with panel gamma 2.2–3.0 looked worse the more mid-tones were lifted.
- Backlight: 100 % instead of 60 % still looks washed out.
- Viewing angle: the screen is viewed head-on.

## Goals / Non-Goals

**Goals:**
- Make the panel's colours match the screenshots with a single tunable factor, chosen on the device.
- Keep the correction at the device boundary, so rendered images, goldens and Figma stay the source of truth.

**Non-Goals:**
- Full colour management, per-hue calibration or ICC profiles.
- Changing the theme colours.
- Greys: a saturation boost leaves them unchanged by design. The grey Remote Control icon only changes if a
  separate follow-up asks for it.

## Decisions

### 1. Saturation boost around Rec. 709 luma

`y = 0.2126 r + 0.7152 g + 0.0722 b`, then each channel `c' = clamp(y + s · (c − y), 0, 255)`, computed in sRGB
space with integer fixed point (factor × 256). Then the colour is truncated to RGB565 as today.

- Luma, not the channel mean, keeps perceived lightness close to the original.
- sRGB space instead of linear: cheap, and the factor is picked by eye anyway.
- Alternative: an HSL/HSV saturation change. Rejected: it shifts lightness more for yellows and blues, and needs
  float conversions per pixel.
- Alternative: retune the theme colours in the renderer. Rejected: screenshots would stop showing what the panel
  shows, and the fix would not reach other users of the `turzx` crate.

### 2. API in `turzx`

`Tone` (`Tone::neutral()`, `Tone::saturation(f)`, clamped to 0–4), `Canvas::rgb565_le_with(&Tone, Rect)` (the
existing `rgb565_le` is the neutral case), and `RevA::set_tone(Tone)`, used by `show_many` and kept across
reconnects. Neutral skips the maths, so the default path is byte-for-byte unchanged.

### 3. Calibration example

`crates/turzx/examples/tone.rs` (public API only, `[PORT] [--flip]`): five columns, saturation factors 1.0 (off),
1.2, 1.4, 1.6 and 1.8. Each column holds the accent, model, stat and state colours, the muted grey and a 4-step grey
ramp. Each column is uploaded with its own `set_tone`. The user picks the column that matches the screenshots.

### 4. Config: `panel_saturation`

A `turzx-claude` config key (float, 0.0–4.0, rejected outside that range), set on `RevA` when the daemon builds
the device. The default is `1.0` (off), because the right factor depends on the panel; the user sets the factor picked in decision 3 in their config. The measured value for the mounted screen (2.4) is recorded in CLAUDE.md and the README.

## Risks / Trade-offs

- [Already vivid colours (state red, amber) clip and lose detail at high factors] → Clamping keeps the hue
  roughly; the calibration shows the state colours next to the accent, so the pick accounts for them.
- [Antialiased text edges against the dark background get the boost too] → They are blends of a colour with
  near-black, so they become slightly more saturated, the same as the solid colour. No fringes appear, because
  greys don't move.
- [The visual pick is subjective] → The labelled columns make it repeatable, and the value is a single config key.

## Open Questions

- None. The mounted screen measured 2.4 on 2026-12-10 (1.8 still looked pale; 2.4 chosen from 1.8–2.6).
