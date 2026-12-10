# Design

## Context

See proposal.md (Why). Current pipeline in `daemon.rs`: once every `TICK` (250 ms) it runs `step`. A step reads the event tail and refreshes the snapshot (every 1 s, or at once on events). It then renders a full `Canvas`, diffs it against `prev` with `dirty_rects` (32 px tiles), and calls `Display::show` per rectangle. `RevA::show` writes header + RGB565 and calls `flush()`, which on a serial port drains the kernel buffer (`tcdrain`). `prev` is updated only after the whole frame went out. Between ticks the loop sleeps in 25 ms slices, but those slices only check the stop flag.

Link facts (CLAUDE.md): ≈165 KB/s, full frame 1.9 s, 480×3 strip 18 ms. The device has no compression and no partial-acknowledgement protocol, so bytes on the wire are the only cost model. Every saving must come from sending fewer bytes, sending sooner, or not finishing stale work.

Remote Control evidence (transcripts on this machine, CLI 2.1.341): `{"type":"bridge-session","bridgeSessionId":"cse_…","lastSequenceNum":…,"ownerAccountUuid":…,"sessionId":…}` repeats while connected. A final record with `"bridgeSessionId":""` and `lastSequenceNum: 0` is written when Remote Control stops. Neither the registry file nor the hook events carry a remote flag.

## Goals / Non-Goals

**Goals:**
- Latency targets from the "Update latency" requirement (100 ms to first pixel, 300 ms for one card).
- Fewer bytes per typical transition (state change, card swap).
- Remote flag in the model and an icon on cards and compact rows.

**Non-Goals:**
- Faster full-frame uploads. The link is the limit; idle↔dashboard switches still take ≈1.9 s, but they become preemptible.
- inotify/kqueue watchers. Polling one `stat` every 25 ms is enough and works the same on macOS.
- Showing remote sessions in the recent-sessions strip.

## Decisions

### 1. Wake on event-log growth, not on the tick
The 25 ms sleep slices also `stat` the events file (size + inode, which `EventTail` already tracks). If the file grew or rotated, the slice loop ends at once and a step runs. Cost: 40 `stat` calls/s, negligible.
*Alternative:* the `notify` crate or raw inotify. Rejected: needs a new dependency or platform code for macOS, and gains nothing measurable over 25 ms.

### 2. Shadow canvas + banded, preemptible push
`prev` is renamed to `shadow` and becomes "what the panel shows now", updated rectangle by rectangle (`blit` of the sent region) as each one is written. The push loop:
1. Diff `shadow` against the new frame and split the rectangles into bands of at most `BAND_BYTES` (≈8 KB ≈ 50 ms of link time). Banding is a generic helper in `turzx::diff`.
2. Send bands in order (top to bottom, as today). After each band, check the event log (same cheap check as decision 1).
3. On new events: stop, run a new step (apply events, snapshot, render), and diff against the shadow. Never against the abandoned frame.

Because the shadow is exact, preempting never leaves garbage, and the final screen always equals the last rendered frame. Brightness changes are sent before bitmap bands, as now.
*Alternative:* render a frame per tick and drop frames when busy (today's behaviour plus a queue). Rejected: one large frame still blocks for its full duration.
*Alternative:* a writer thread with a channel. Rejected: same result with more machinery; the loop is single-threaded and `Display` is not `Send`-bound in the trait.

### 3. One flush per push, not per rectangle
Add `Display::show_many(&Canvas, &[Rect])` with a default implementation that loops over `show`. `RevA` overrides it: it writes every header+payload, then calls `flush()` once. A band list is sent with one `show_many` call, so the drain wait happens once per band, which is where the preemption check is anyway. `Sim` keeps the default, so tests still see each rectangle.
*Alternative:* drop `flush` entirely. Rejected: the drain marks a band as done, so preemption needs it; without it the kernel buffer would hide up to 4 KB of stale data.

### 4. Untinted cards
`card_frame` fills with `BG_SURFACE` regardless of state (drop `CARD_TINT`). The state stays visible through the accent bar, pill, elapsed colour and attention border. A card state change then costs the bar, pill and text pixels (≈15–25 % of the card). Cards swapping slots no longer resend their backgrounds. Goldens are regenerated, and the Figma frame is updated to match.
*Alternative:* keep the tint and accept ≈0.35 s per state change. Rejected: it fails the 300 ms target once the pill and border are added.

### 5. Tile size stays 32
Smaller tiles cut waste around antialiased text but multiply headers. Each header is 6 bytes, so waste comes from bounding boxes, not header count. With one flush per band the header cost is irrelevant. Measure tile sizes 16 and 32 on the demo transitions (task 1.4) and keep 32 unless 16 saves >15 % bytes.

Measured on the `dashboard` demo scenario (tinted cards, before decision 4), dirty bytes per tile size:

| transition                     | tile 8 | tile 16 | tile 32 | tile 64 |
|--------------------------------|-------:|--------:|--------:|--------:|
| card 1 working → permission    | 59 228 |  59 516 |  60 516 |  65 760 |
| cards 1 and 2 swap             | 18 502 |  22 784 |  25 676 |  43 782 |
| clock +1 s                     |    972 |     976 |   1 004 |   1 008 |

Tile 16 saves 1.6 % and 11 %, below the 15 % bar, so the tile size stays 32.

### 6. Remote flag from transcript records
`TranscriptInfo` gets `remote: bool`. A `bridge-session` record sets it to `!bridgeSessionId.is_empty()`. The id itself is dropped at once, per the privacy rules. Add `"bridge-session"` to the `INTERESTING` pre-filter. `Session.remote` is copied from the transcript info in `Tracker::snapshot`. Transcripts are already re-read incrementally every snapshot (≤1 s), which meets the 2 s target.
*Alternative:* hook events. Rejected: no hook fires on Remote Control connect/disconnect.

### 7. Remote icon as a pixel bitmap
Same technique as `MASCOT`: an 11×11 one-bit bitmap (a dot with two broadcast arcs) drawn with `fill_rect` cells. The fonts stay untouched (OFL, no subsetting), and the icon looks identical at every size. Colour `TEXT_MUTED`. It goes at the title's x position; the title shifts right by the icon width + 6 px and its truncation width shrinks by the same amount. Cards use 2 px cells (22 px), compact rows 1.5 px rounded (16 px), vertically centred on the title line.

### 8. Push instrumentation
`log::debug!` per completed or preempted push: number of rectangles, bytes, elapsed ms, and `preempted=true|false`. Used for the hardware verification task; off by default.

## Risks / Trade-offs

- [Untinted cards look flatter than the Figma reference] → The accent bar and pill carry the state; if it reads worse on the panel, a tint confined to the 24 px left gutter keeps most of the saving.
- [Rapid event bursts (streamed tool use) keep preempting, so nothing large ever finishes] → After 3 preemptions in a row, the next frame is sent to the end. Bursts of `PreToolUse`/`PostToolUse` that do not change the rendered frame cost one render+diff and no bytes.
- [Remote Control record format is undocumented and may change] → Parse tolerantly; unknown or missing fields mean "not remote", which degrades to today's display.
- [A crash while Remote Control is on leaves no empty-id record] → The flag only applies to live sessions; once the process is gone the session leaves the live list.

## Migration Plan

No config or state migration. Deploy by rebuilding and restarting the user service. Roll back by reverting the commit; no persisted format changes.

## Hardware measurements (2026-12-10, release build, `flip = true`)

The hook events came from `turzx-claude hook` on stdin, for one live session. The times are from the debug push log; the start of a push = log time − push duration.

| case | first bytes after hook | on screen after hook | bytes |
|---|---:|---:|---:|
| full redraw after connect | – | 1 902 ms | 307 200 |
| working → PERMISSION (one card + header counter) | ≈ 27 ms | ≈ 105 ms | 12 608 |
| PERMISSION answered while blinking (pill, bar, card border and outer blink frame) | ≈ 10 ms | ≈ 303 ms | 47 488 |
| PERMISSION answered 61 ms later (preemption) | ≈ 15 ms | old frame abandoned 46 ms after the answer; newest frame complete 152 ms after it | 14 912 + 15 574 |

Throughput matches the earlier measurement: 47 488 B in 293 ms ≈ 162 KB/s. One blink toggle (outer frame + card border) costs 27 008 B ≈ 170 ms, sent every 0.5 s while pulsing. The answer case lands at 303 ms because it also erases the outer frame, which is not a one-card change. The one-card permission change takes 105 ms, well inside the 300 ms target.
