# Tasks

## 1. Transcript: experiment flag and served model

- [x] 1.1 Add `"atis-latch"` to `INTERESTING` and an `experiment: bool` to `TranscriptInfo`, set from the latest record's non-empty `atis`. Verify with a unit test in `claude/transcript.rs` covering set, cleared by a later empty record, and absent, mirroring `remote_control_follows_latest_bridge_record`.
- [x] 1.2 Track `last_model: Option<(String, f64)>` from the newest assistant record that is not `<synthetic>` and not `isSidechain: true`. Verify with a unit test showing that a sidechain or synthetic record does not replace it.
- [x] 1.3 Record the `atis-latch` format (fields, empty vs non-empty, CLI version) in `CLAUDE.md` under Claude Code internals, and verify the text names only the flag as kept.

## 2. Status line: selected model per session

- [x] 2.1 Confirm the status line input fields for the session id and model id: fetch the Claude Code status line docs with `ctx7`, then check one real payload. Verify the field names used in 2.2 match both.
- [x] 2.2 Add `paths::models_dir()` and, in `statusline.rs`, write `models/<session_id>.json` (`model`, `since`) atomically, only when the model changed. Accept only safe session ids and concrete `claude-` model ids. Verify with unit tests: first write, unchanged run keeps `since`, switch updates it, unsafe id and alias are skipped, and a write error leaves the exit status unchanged.
- [x] 2.3 Measure a release `statusline` run with an existing unchanged model file, and verify it stays under 5 ms.

## 3. Tracker: flags on the session

- [x] 3.1 Add `experiment` and `model_mismatch` to `Session` (update `model::tests::mk`), fill them in `tracker.rs` from the transcript and an mtime-cached reader of the session's model file, comparing ids with `norm` (lowercase, strip `[...]`). Verify with tracker tests: mismatch, `[1m]` match, reply before a switch, synthetic reply, and no model file.
- [x] 3.2 Delete a session's model file when the session ends, and sweep files older than 7 days at startup. Verify with a tracker test using a temp state dir.
- [x] 3.3 Verify with a test that no `atis` value appears in the serialized snapshot or in `models/*.json`.

## 4. Rendering

- [x] 4.1 Append the muted "EXP" run to the card meta line, and show `! <model>` in `LIMIT_HIGH` on mismatch. Verify with renderer tests on `meta()` text, including privacy mode.
- [x] 4.2 Add a warning bitmap icon and draw it before the title on compact rows with a mismatch, before the remote icon when both apply. Verify with a renderer test that the title is truncated to make room.
- [x] 4.3 Add goldens `card-experiment.png` and `card-model-mismatch.png`, plus a mismatch row in the compact-row golden, regenerate with `UPDATE_GOLDEN=1`, and review the PNGs visually.
- [x] 4.4 Add the experiment and mismatch card variants to Figma file `2qQldwLmhxtjOeRBpfvB2X`, and verify they match the goldens.

## 5. Integration

- [x] 5.1 Run `cargo test --locked` and `pre-commit run --all-files`, and verify both pass.
- [ ] 5.2 Run the daemon against the real screen. Verify that "EXP" appears for a session whose transcript has a non-empty `atis`, and that a hand-edited model file with a different model shows the warning within 2 seconds and clears after restoring it.
