# Tasks

## 1. Screen library (`crates/turzx`)

- [x] 1.1 Add `Display::show_many(&Canvas, &[Rect])` with a default loop over `show`; override in `RevA` to write all headers+payloads and `flush()` once. Verify with a `reva.rs` test: the fake transport sees the same bytes as N `show` calls and one flush (count flushes in the fake).
- [x] 1.2 Add `diff::bands(rects, max_bytes)`: split rectangles into row bands of at most `max_bytes` RGB565 payload, keeping order, and group them into batches. Verify with unit tests: the union of the output equals the input, no batch exceeds the limit, and a full frame at 8 KB gives ≈38 batches.
- [x] 1.3 Make sure `Canvas::blit`/`crop` can copy a sub-rectangle from one canvas into the same position of another (add a `copy_rect` helper if needed). Verify with a unit test. Run `scripts/check-crate-graph.sh` (through `pre-commit run --all-files`) to confirm no new dependencies.
- [x] 1.4 Measure dirty bytes for tile sizes 16 vs 32 on the demo transitions (working→permission, card swap, clock tick) in a throwaway test. Keep 32 unless 16 saves >15 %; record the numbers in design.md decision 5.

## 2. Daemon: wake-up and preemptible push

- [x] 2.1 Add `EventTail::has_new()` (a stat-only check of inode/size against the read offset) and use it in the `run` sleep slices to end the wait early. Verify with an `events.rs` unit test (false after `read`, true after an append, true after rotation).
- [x] 2.2 Replace `prev` with a `shadow` canvas updated per sent batch (via 1.3). Push batches from 1.2 with `show_many`, check `has_new()` between batches, and on new events abandon the frame and re-run the step against the shadow. Cap at 3 consecutive preemptions. Reconnect still clears the shadow for a full redraw. Verify with daemon tests on `Sim`: (a) a hook appended mid-push stops the old frame, and the final `Sim` contents equal the latest rendered frame pixel for pixel; (b) the existing `reconnect_after_unplug_redraws_fully` still passes; (c) after 3 preemptions the fourth frame completes.
- [x] 2.3 Add the debug push log (rects, bytes, ms, preempted). Verify `RUST_LOG=debug` output in a test or in the manual run of task 5.1.

## 3. Untinted cards

- [x] 3.1 Remove `CARD_TINT` from `card_frame` (background is `BG_SURFACE` for every state). Regenerate goldens with `UPDATE_GOLDEN=1 cargo test --locked -p turzx-claude --test render` and review every changed PNG by eye.
- [x] 3.2 Add a render test: two snapshots whose cards swap slots resend no background-only rows (the dirty area is below 70 % of the two cards' area; measured 65 %, tile bounding boxes still cover the text rows), and a working→permission change of one card stays under 300 ms worth of bytes (≤ 49 KB). Verify the test passes.

## 4. Remote Control flag and icon

- [x] 4.1 In `transcript.rs`, add `"bridge-session"` to `INTERESTING` and track `remote: bool` from the latest record (`bridgeSessionId` non-empty). Store no ids. Verify with tests: connect → true, later empty id → false, no records → false, and the secret id string never appears in `TranscriptInfo`'s `Debug` output.
- [x] 4.2 Add `remote: bool` to `model::Session`, filled by `Tracker::snapshot` from the transcript info; set it in `render/demo.rs` scenarios where useful. Verify with a tracker test: a live session with a connected bridge record has `remote == true`.
- [x] 4.3 Draw the remote icon (pixel bitmap, `TEXT_MUTED`) before the title on cards and compact rows, shifting and truncating the title. Keep it in privacy mode. Add golden(s) `card-remote.png` and a compact-row case, regenerate and review. Verify the existing title-truncation tests still pass.
- [x] 4.4 Document the `bridge-session` record (non-empty id = connected, empty = disconnected, CLI 2.1.341) in CLAUDE.md's "Facts not obvious from the code" and mention the icon in README.md's screen description. Verify by reading the rendered Markdown.

## 5. Hardware verification

- [x] 5.1 On the real screen (`flip = true`), run the daemon with `RUST_LOG=debug`. Trigger a permission prompt and answer it quickly, then make two sessions swap order. Confirm from the push log that the first batch goes out <100 ms after the hook and the one-card change finishes <300 ms, and that preempted pushes leave no stale pixels. Record the measured numbers in the change's design.md.
- [ ] 5.2 Start `/remote-control` in a live session and confirm the icon appears within 2 s and disappears within 2 s after disconnecting.
- [x] 5.3 Run `pre-commit run --all-files` and `cargo test --locked --workspace`; both pass.

## Workflow follow-up

- Update the Figma reference (`2qQldwLmhxtjOeRBpfvB2X`) with the untinted card and the remote icon.
- Archive the change after review.
