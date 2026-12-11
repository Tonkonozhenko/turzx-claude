# Proposal

## Why

Claude Code silently enrols some sessions in server-side A/B experiments. The transcript gets an
undocumented `atis-latch` record whose non-empty `atis` value is an experiment assignment id. Such
experiments can change the system prompt and settings. Users also worry that a session could be
served a different model than the one it shows. Neither is visible anywhere today, and the screen
already reads the transcript, so it can show both at a glance.

## What Changes

- The tracker reads `atis-latch` records from each live session's transcript and keeps only
  whether the latest one carries a non-empty `atis`. The id itself is never stored, logged or shown.
- The `statusline` wrapper additionally records, per session, the model Claude Code reports as
  selected (`model.id` from the status line input).
- The tracker compares that selected model with the model in the session's newest main-thread
  assistant reply (`message.model`, ignoring `<synthetic>`). Replies sent before the selection
  changed don't count, so switching models with `/model` raises no warning.
- A session card shows a small "EXP" tag on its meta line while the session is in an experiment.
- A session card shows the served model in the alert colour with a warning mark when it differs
  from the selected model. A compact row shows the warning mark before the title.
- Golden PNGs and the Figma reference get the new card variants.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `claude-activity-tracking`: adds experiment detection and model-mismatch detection for live
  sessions.
- `activity-display`: adds the experiment tag and the model-mismatch warning on cards and compact
  rows.

## Impact

- `crates/turzx-claude/src/claude/transcript.rs`: parse `atis-latch` records.
- `crates/turzx-claude/src/statusline.rs`, `paths.rs`: write the per-session selected model.
- `crates/turzx-claude/src/tracker.rs`, `model.rs`: new `experiment` and `model_mismatch` session
  fields.
- `crates/turzx-claude/src/render/renderer.rs`, `theme.rs`: tag and warning drawing.
- `crates/turzx-claude/tests/golden/`: new and regenerated PNGs. Figma file `2qQldwLmhxtjOeRBpfvB2X`.
- `CLAUDE.md`: record the `atis-latch` format next to the other Claude Code internals.
- No new dependencies. The status line run stays cheap: one small file write, only when the
  selected model changes.
- The mismatch check works only for users who installed the status line wrapper
  (`turzx-claude install-hooks`). Without it, no warning is shown.
