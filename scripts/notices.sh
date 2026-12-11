#!/usr/bin/env sh
# Regenerate THIRD-PARTY-NOTICES.txt: Rust dependency licences (cargo-about)
# followed by the SIL OFL texts of the fonts embedded in claude-turzx.
set -eu
cd "$(dirname "$0")/.."
out=THIRD-PARTY-NOTICES.txt
cargo about generate --locked --fail about.hbs > "$out.tmp"
for f in crates/claude-turzx/assets/fonts/*-OFL.txt; do
    family=$(basename "$f" -OFL.txt)
    files=$(cd crates/claude-turzx/assets/fonts && ls "$family"-*.ttf | tr '\n' ' ')
    {
        printf '\n================================================================================\n'
        printf 'SIL Open Font License 1.1: %s font\n\nEmbedded files: %s\n\n' "$family" "$files"
        cat "$f"
    } >> "$out.tmp"
done
mv "$out.tmp" "$out"
