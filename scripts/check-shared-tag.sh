#!/usr/bin/env bash
# The crates shared with porthmos-node all come from one commit of it. Fails unless Cargo.toml names one
# source for them, and that source is the latest shared-N tag. Until the first such tag, a rev is accepted.
# Not v*: a v* tag on porthmos-node starts a release of the Node.
# Usage: check-shared-tag.sh [Cargo.toml]
set -euo pipefail

manifest=${1:-$(dirname "$0")/../Cargo.toml}
remote=${SHARED_REMOTE:-https://github.com/Tolmon/porthmos-node}

pins=$(sed -nE 's#.*git = "https://github\.com/Tolmon/porthmos-node", (rev|tag|branch) = "([^"]+)".*#\1 \2#p' "$manifest" | sort -u)
[ -n "$pins" ] || { echo "no porthmos-node crate found in $manifest" >&2; exit 1; }
[ "$(wc -l <<<"$pins")" = 1 ] || { printf 'the shared crates name different sources:\n%s\n' "$pins" >&2; exit 1; }

tags=$(git ls-remote --tags --refs "$remote" 'shared-*')
latest=$(sed -nE 's,.*refs/tags/(shared-[0-9]+)$,\1,p' <<<"$tags" | sort -V | tail -n 1)
if [ -z "$latest" ]; then
  echo "porthmos-node has no shared tag yet; building from $pins"
  exit 0
fi
if [ "$pins" != "tag $latest" ]; then
  echo "the shared crates are at $pins; the latest shared tag is $latest" >&2
  exit 1
fi
echo "the shared crates are at $latest"
