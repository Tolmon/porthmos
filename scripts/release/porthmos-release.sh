#!/usr/bin/env bash
# Run the release tool from the porthmos-node commit that Cargo.toml pins, installing it on first use.
#   scripts/release/porthmos-release.sh package --product gui ...
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
read -r kind ref < <(sed -nE 's#^porthmos-update = .*porthmos-node", (rev|tag) = "([^"]+)".*#\1 \2#p' "$root/Cargo.toml") ||
  { echo "no porthmos-node pin for porthmos-update found in Cargo.toml" >&2; exit 1; }
dir=$root/target/release-tool/$ref
cargo install --locked --quiet --git https://github.com/Tolmon/porthmos-node "--$kind" "$ref" porthmos-release --root "$dir" >&2
exec "$dir/bin/porthmos-release" "$@"
