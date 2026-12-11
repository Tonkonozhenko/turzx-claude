#!/usr/bin/env sh
# Keep the generic `turzx` library free of app concerns (design R1/R10).
# Every workspace crate must be listed here; changing the table is a deliberate edit.
set -eu
cd "$(dirname "$0")/.."
errors=$(cargo metadata --format-version 1 --locked --no-deps | jq -r '
  # workspace crate -> workspace crates it may depend on
  { "turzx": [], "claude-turzx": ["turzx"] } as $allowed_ws
  # turzx: allowed normal (non-dev) external dependencies
  | ["ab_glyph", "log", "png", "rustybuzz", "serialport", "thiserror", "tiny-skia"] as $turzx_ext
  | [.packages[].name] as $ws
  | .packages[]
  | .name as $crate
  | if ($allowed_ws | has($crate) | not) then
      "\($crate): not listed in scripts/check-crate-graph.sh"
    else
      (.dependencies[] | select(.kind != "dev") | .name) as $dep
      | if ($ws | index($dep)) then
          select(($allowed_ws[$crate] | index($dep)) | not)
          | "\($crate): may not depend on workspace crate \($dep)"
        elif $crate == "turzx" then
          select(($turzx_ext | index($dep)) | not)
          | "turzx: dependency \($dep) is not in the generic-library allowlist"
        else empty end
    end
')
if [ -n "$errors" ]; then
    printf '%s\n' "$errors" >&2
    exit 1
fi
