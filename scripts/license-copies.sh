#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# Each crate's LICENSE and NOTICE (copied in so the package carries them) match the root files byte for byte.
set -euo pipefail
cd "$(dirname "$0")/.."
status=0
for f in crates/*/LICENSE crates/*/NOTICE; do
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
