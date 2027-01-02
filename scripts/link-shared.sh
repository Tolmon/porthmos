#!/usr/bin/env bash
# Point the crates shared with porthmos-node at a local checkout of it, or back at what Cargo.toml names.
#   scripts/link-shared.sh /path/to/porthmos-node   link
#   scripts/link-shared.sh off                      unlink
set -euo pipefail
cd "$(dirname "$0")/.."
local_file=.cargo/local.toml
case "${1:-}" in
  off) rm -f "$local_file"; echo "shared crates: using porthmos-node as Cargo.toml names it" ;;
  "") echo "usage: $0 <path-to-porthmos-node>|off" >&2; exit 2 ;;
  *)
    dir=$(cd "$1" && pwd)
    [ -f "$dir/crates/api/Cargo.toml" ] || { echo "$dir is not a porthmos-node checkout" >&2; exit 1; }
    {
      echo '[patch."https://github.com/Tolmon/porthmos-node"]'
      for manifest in "$dir"/crates/*/Cargo.toml "$dir"/crates/libs/*/Cargo.toml; do
        name=$(sed -n 's/^name = "\(.*\)"$/\1/p' "$manifest" | head -n 1)
        # only what the app names: cargo warns about a patch nothing uses
        if grep -q "^$name = { git" Cargo.toml; then echo "$name = { path = \"${manifest%/Cargo.toml}\" }"; fi
      done
    } > "$local_file"
    echo "shared crates: using $dir" ;;
esac
