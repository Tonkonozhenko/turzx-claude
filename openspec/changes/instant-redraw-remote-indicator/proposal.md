# Proposal

## Why

The screen lags behind Claude Code. A hook event waits up to one 250 ms tick before the daemon reads it. The upload then blocks the loop for as long as the dirty area takes on a link that moves about 165 KB/s. A state change repaints a whole tinted card (≈0.35 s), a card reorder repaints several (≈1 s), and events that arrive meanwhile wait for the upload to finish. The user sees the dashboard catch up, not react.

Sessions driven through Claude Code Remote Control (from claude.ai or the phone app) look the same as local ones. When such a session waits for input, the user can't tell that the answer is expected on another device.

## What Changes

- The daemon wakes on new hook events within a few tens of milliseconds instead of at the next 250 ms tick.
- Screen uploads become preemptible. Large dirty regions go out in short bands. Between bands the daemon checks for new events. If the state changed, it re-renders and diffs against what is actually on the panel, so the newest state wins and stale intermediate frames never finish painting.
- One serial flush per frame instead of one per rectangle, so no drain gap between rectangles.
- Card backgrounds no longer take a tint from the state colour. A state change, or two cards swapping slots, then repaints only the accent bar, pill, text and border, not the whole card. This is a visual change: regenerate the golden PNGs.
- Debug logging of each push (rectangles, bytes, milliseconds), so latency can be checked on the hardware.
- New: the tracker detects whether a live session is under Remote Control. It reads `bridge-session` transcript records: a non-empty `bridgeSessionId` means connected, an empty one means disconnected.
- New: cards and compact rows show a small remote icon before the title of a remote-controlled session.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `activity-display`: new requirements "Update latency" (latency targets, newest state wins) and "Remote Control indicator".
- `claude-activity-tracking`: new requirement "Remote Control detection".

## Impact

- `crates/turzx`: `Display` gets a way to batch rectangles under one flush (`RevA` writes all, flushes once); the diff helper gains band splitting. Both stay generic and know nothing about Claude.
- `crates/turzx-claude/src/daemon.rs`: event-driven wake-up, preemptible push loop, shadow canvas of the panel contents.
- `crates/turzx-claude/src/claude/transcript.rs`, `tracker.rs`, `model.rs`: `remote` flag on `Session`.
- `crates/turzx-claude/src/render/`: remote icon, untinted cards. Golden PNGs regenerated. The Figma reference (`2qQldwLmhxtjOeRBpfvB2X`) should get the icon and the untinted card.
- No new dependencies.
