# Design

## Context

- `TranscriptInfo` already reads each live transcript incrementally. A byte pre-filter (`INTERESTING`)
  picks the lines worth JSON-decoding. It already keeps the latest non-synthetic `message.model`
  and the Remote Control flag. The Remote Control flag is the model for keeping only a boolean.
- `turzx-claude statusline` runs on every status line refresh. It saves plan limits to one global
  `limits.json`, which `LimitsReader` re-reads when its mtime changes. Like the hook path, it must
  stay cheap.
- The meta line on a card is a list of coloured text runs (project · model · detail) truncated to
  the card width. Compact rows have no meta line, only an optional icon and the title.
  `model_short` shows only the model family (`opus`), so a swap within a family would not be
  visible from the name alone.
- Subagents write their own transcripts under `<session>/subagents/`, so the main transcript holds
  main-thread replies. A check of local history found no main-thread model switches inside any
  session.

## Goals / Non-Goals

**Goals:**
- Read the experiment flag and the served model from the transcript, and the selected model from
  the status line, with no new dependencies.
- Keep privacy: no `atis` value and no other status line field ends up in state, logs or the screen.

**Non-Goals:**
- Reading `~/.claude.json` (`cachedExperimentData`, `clientDataCacheSlots`). It is a cache that
  belongs to Claude Code, it is account-wide rather than per session, and it holds prompt text.
- Judging output quality, effort or thinking budget. Nothing local shows these reliably.
- Naming which experiment a session is in.

## Decisions

### Experiment flag from `atis-latch`

Add `"atis-latch"` to `INTERESTING`, and in `ingest` set
`self.experiment = s(&rec, "atis").is_some_and(|a| !a.is_empty())`, so the latest record wins. This is
the same pattern as `bridge-session`. The value is dropped right after the check.

### Served model with its time

Keep `last_model: Option<(String, f64)>`: the model and timestamp of the newest assistant record
that is not `<synthetic>` and not `isSidechain: true`. The existing `model` field, which the meta
line shows, comes from the same record. The meta line keeps showing the served model as before.

### Selected model: one small file per session

The wrapper parses `session_id` and `model.id` from the status line input, which it already
decodes. It writes `$XDG_STATE_HOME/turzx/models/<session_id>.json` = `{"model": "...", "since": <epoch s>}`
atomically, with the same temp-and-rename as `save_limits`. Before writing, it reads the existing
file and skips the write when the model is unchanged, so `since` keeps the first time the selection
was seen and most runs only read a file of about 60 bytes.

- `session_id` is accepted only if it matches `[A-Za-z0-9-]{1,64}`. This prevents path traversal.
- A selection that is not a concrete id (no `claude-` prefix, for example an alias) is not
  recorded. Mismatch detection then stays off for that session instead of giving false alarms.
- Rejected alternative: one shared map file. Parallel sessions refresh the status line
  concurrently, so read-modify-write on one file would race or need locking. Per-session files
  have neither problem.
- Rejected alternative: adding it to `limits.json`, which is global, for the same reason.

The tracker reads the file for each live session through a small mtime-cached reader, like
`LimitsReader`. When a session ends, the tracker deletes its file. At startup it deletes files older
than 7 days, which covers sessions that ended while the daemon wasn't running.

### Comparison

`mismatch = last_model.ts > since && norm(last_model.id) != norm(selected)`. Here `norm` lowercases
the id and strips a bracketed suffix (`[1m]`). Both timestamps are wall-clock seconds on the same
machine. A reply from before a `/model` switch is older than `since`, so a switch raises no false
alarm. `Session` gets `experiment: bool` and `model_mismatch: bool`. The served model is already in
`Session::model`.

A configured fallback model (Claude Code's fallback when the main model is overloaded) also
triggers the warning. That is intended, because the reply really did come from a different model.

### Rendering

- EXP tag: a final `run("EXP", th::TEXT_MUTED)` after the detail, joined with the usual ` · `
  separator. It goes last, so on a narrow card it is the first part cut off and the permission
  detail stays visible.
- Card mismatch: the model run becomes `! <short name>` in `th::LIMIT_HIGH` (the alert red already
  used for high plan usage). It stays a text run because `draw_runs` draws only text.
- Compact mismatch: a small bitmap warning icon in `LIMIT_HIGH` before the title, drawn by the
  same `draw_bitmap` path as `REMOTE_ICON`. When both icons apply, the warning comes first.
- Nothing changes in the dirty-rect path: the existing frame diff sends only the changed meta line
  or title area.
- New goldens: `card-experiment.png`, `card-model-mismatch.png`, and a compact-row variant in
  `five-sessions.png`. Add the same variants to the Figma file.

## Risks / Trade-offs

- [The `atis-latch` format is undocumented and may change or disappear] → Parse it tolerantly. If
  the record vanishes, the flag reads false, which is harmless. Record the format in CLAUDE.md with
  the CLI version.
- [The status line input field names (`session_id`, `model.id`) are assumptions] → Confirm them
  against the Claude Code status line docs and one real payload before relying on them.
- [`atis` is assumed to mean "experiment", based on community reverse-engineering] → The tag says
  only "EXP" and implies nothing about quality.
- [A clock step between the status line run and the transcript timestamps] → At worst one reply is
  judged against the previous selection. The next reply corrects it.
- [Stale state files] → Deleted when the session ends and swept at startup.
