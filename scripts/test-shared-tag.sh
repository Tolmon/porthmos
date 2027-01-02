#!/usr/bin/env bash
# check-shared-tag.sh against a throwaway repository.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export SHARED_REMOTE=$tmp/node
git init -q "$SHARED_REMOTE"
node() { git -C "$SHARED_REMOTE" -c user.name=ci -c user.email=ci@localhost -c tag.gpgsign=false -c commit.gpgsign=false "$@"; }
node commit -q --allow-empty -m one

pin() { echo "porthmos-$1 = { git = \"https://github.com/Tolmon/porthmos-node\", $2 }"; }
passes() { bash "$here/check-shared-tag.sh" "$tmp/Cargo.toml" >/dev/null 2>&1; }
expect() { # pass|fail, what
  if passes; then got=pass; else got=fail; fi
  [ "$got" = "$1" ] || { echo "$2: expected $1, got $got" >&2; exit 1; }
}

pin api 'rev = "abc"' > "$tmp/Cargo.toml"
expect pass "a rev before the first tag"
pin ops 'rev = "def"' >> "$tmp/Cargo.toml"
expect fail "two sources"
node tag shared-9
node tag shared-10
node tag v11.0.0
pin api 'tag = "shared-9"' > "$tmp/Cargo.toml"
expect fail "behind the latest tag"
pin api 'rev = "abc"' > "$tmp/Cargo.toml"
expect fail "a rev once there is a tag"
pin api 'tag = "shared-10"' > "$tmp/Cargo.toml"
expect pass "the latest tag"
: > "$tmp/Cargo.toml"
expect fail "no shared crate found"
echo "shared tag check: ok"
