#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# Each released crate (`publish = true` in its Cargo.toml) carries LICENSE and NOTICE copies (so its package does)
# that match the root files byte for byte. Copies in the other crates are checked too when present.
set -euo pipefail
cd "$(dirname "$0")/.."
status=0
for manifest in crates/*/Cargo.toml; do
  dir=$(dirname "$manifest")
  if grep -qE '^publish[[:space:]]*=[[:space:]]*true' "$manifest"; then
    for root in LICENSE NOTICE; do
      if [ ! -e "$dir/$root" ] && [ ! -L "$dir/$root" ]; then
        echo "$dir/$root is missing; the package must carry it: copy the root $root" >&2
        status=1
      fi
    done
  fi
done
for f in crates/*/LICENSE crates/*/NOTICE; do
  [ -e "$f" ] || [ -L "$f" ] || continue
  root=$(basename "$f")
  if [ -L "$f" ]; then
    echo "$f is a link; packages from a checkout without symlinks would carry the link text: copy $root instead" >&2
    status=1
  elif ! cmp -s "$f" "$root"; then
    echo "$f differs from the root $root: copy it again" >&2
    status=1
  fi
done
exit "$status"
