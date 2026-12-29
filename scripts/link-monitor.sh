#!/usr/bin/env bash
# Point the porthmos-monitor crate at a local checkout, or back at the tag.
#   scripts/link-monitor.sh /path/to/porthmos-monitor   link
#   scripts/link-monitor.sh off                        unlink
set -euo pipefail
cd "$(dirname "$0")/.."
local_file=.cargo/local-monitor.toml
case "${1:-}" in
  off) rm -f "$local_file"; echo "porthmos-monitor: using the tagged release" ;;
  "") echo "usage: $0 <path-to-porthmos-monitor>|off" >&2; exit 2 ;;
  *)
    dir=$(cd "$1" && pwd)
    [ -f "$dir/porthmos-monitor/Cargo.toml" ] || { echo "$dir is not a porthmos-monitor checkout" >&2; exit 1; }
    {
      echo '[patch."https://github.com/Tolmon/porthmos-monitor"]'
      for crate in "$dir"/porthmos-*/; do
        echo "$(basename "$crate") = { path = \"${crate%/}\" }"
      done
    } > "$local_file"
    echo "porthmos-monitor: using $dir" ;;
esac
