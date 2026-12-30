#!/bin/sh
# Install the packages on clean Debian and Fedora containers and remove them again.
#   scripts/release/test-linux-packages.sh <dir with the .deb and .rpm>
set -eu
[ $# -eq 1 ] || { echo "usage: test-linux-packages.sh <package-dir>" >&2; exit 2; }
packages=$(cd "$1" && pwd)

# shellcheck disable=SC2016 # expands inside the container
check='
  set -eu
  [ "$(cat /usr/lib/porthmos/porthmos-gui.origin)" = package ]
  [ "$(readlink -f /usr/bin/porthmos-gui)" = /usr/lib/porthmos/porthmos-gui ]
  porthmos-gui --version
  if ldd /usr/lib/porthmos/porthmos-gui | grep "not found"; then exit 1; fi
  [ -f /usr/share/applications/porthmos-gui.desktop ]
  [ -f /usr/share/icons/hicolor/scalable/apps/porthmos-gui.svg ]
'
# shellcheck disable=SC2016
gone='[ ! -e /usr/bin/porthmos-gui ] && [ ! -e /usr/lib/porthmos ]'

docker run --rm -v "$packages:/packages:ro" debian:bookworm-slim sh -c "
  apt-get update -qq && apt-get install -y -qq --no-install-recommends /packages/*.deb > /dev/null
  $check
  apt-get remove -y -qq porthmos-gui > /dev/null && $gone"
echo "deb: ok"

docker run --rm -v "$packages:/packages:ro" fedora:latest sh -c "
  dnf install -y -q --setopt=install_weak_deps=False /packages/*.rpm > /dev/null
  $check
  dnf remove -y -q porthmos-gui > /dev/null && $gone"
echo "rpm: ok"
