#!/usr/bin/env bash
# Build the .deb and .rpm from an already built Linux program. Needs dpkg-deb and rpmbuild.
#   scripts/release/linux-packages.sh <binary> <version> <x86_64|aarch64> <out-dir>
set -euo pipefail
[ $# -eq 4 ] || { echo "usage: linux-packages.sh <binary> <version> <x86_64|aarch64> <out-dir>" >&2; exit 2; }
root=$(cd "$(dirname "$0")/../.." && pwd)
binary=$(realpath "$1")
# A tilde sorts 2026.5.0~dev.1 before 2026.5.0 for dpkg and rpm; a hyphen would sort after.
version=${2/-/\~}
version=${version//-/.}
arch=$3
case $arch in
  x86_64) deb_arch=amd64 ;;
  aarch64) deb_arch=arm64 ;;
  *) echo "unsupported architecture: $arch" >&2; exit 2 ;;
esac
mkdir -p "$4"
out=$(realpath "$4")
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
umask 022

# The program and its origin marker live together; /usr/bin only holds a link.
tree=$work/tree
install -Dm755 "$binary" "$tree/usr/lib/porthmos/porthmos-gui"
printf 'package\n' > "$work/origin"
install -Dm644 "$work/origin" "$tree/usr/lib/porthmos/porthmos-gui.origin"
mkdir -p "$tree/usr/bin"
ln -s ../lib/porthmos/porthmos-gui "$tree/usr/bin/porthmos-gui"
install -Dm644 "$root/packaging/porthmos-gui.desktop" "$tree/usr/share/applications/porthmos-gui.desktop"
install -Dm644 "$root/assets/icon/porthmos.svg" "$tree/usr/share/icons/hicolor/scalable/apps/porthmos-gui.svg"
install -Dm644 "$root/LICENSE" "$tree/usr/share/doc/porthmos-gui/copyright"

summary="File manager for local files and servers"
description="Dual-panel file manager for SFTP, SCP, FTP, WebDAV and S3, with server tools."
url=https://github.com/Tolmon/porthmos

# The window and graphics libraries are loaded at run time, so no tool can find them in the binary.
cp -a "$tree" "$work/deb"
mkdir "$work/deb/DEBIAN"
cat > "$work/deb/DEBIAN/control" << CONTROL
Package: porthmos-gui
Version: $version
Architecture: $deb_arch
Maintainer: Porthmos <$url>
Installed-Size: $(du -sk "$tree" | cut -f1)
Depends: libc6 (>= 2.35), libgcc-s1, libwayland-client0, libwayland-cursor0, libxkbcommon0, libxkbcommon-x11-0, libx11-6, libx11-xcb1, libxcursor1, libxi6
Recommends: libdbus-1-3, libvulkan1, libgl1, libegl1, xdg-utils, xdg-desktop-portal
Section: net
Priority: optional
Homepage: $url
Description: $summary
 $description
CONTROL
dpkg-deb --root-owner-group --build "$work/deb" "$out/porthmos-gui_${version}_$deb_arch.deb"

requires=
for library in libwayland-client.so.0 libwayland-cursor.so.0 libxkbcommon.so.0 libxkbcommon-x11.so.0 \
  libX11.so.6 libX11-xcb.so.1 libXcursor.so.1 libXi.so.6; do
  requires="$requires
Requires: $library()(64bit)"
done
cat > "$work/porthmos-gui.spec" << SPEC
%global debug_package %{nil}
%global __os_install_post %{nil}
%global _build_id_links none
Name: porthmos-gui
Version: $version
Release: 1
Summary: $summary
License: PolyForm-Noncommercial-1.0.0
URL: $url$requires
Recommends: libvulkan.so.1()(64bit)
Recommends: libGL.so.1()(64bit)
Recommends: libEGL.so.1()(64bit)
Recommends: libdbus-1.so.3()(64bit)
Recommends: xdg-utils
Recommends: xdg-desktop-portal

%description
$description

%install
cp -a "$tree/." %{buildroot}/

%files
%dir /usr/lib/porthmos
/usr/lib/porthmos/porthmos-gui
/usr/lib/porthmos/porthmos-gui.origin
/usr/bin/porthmos-gui
/usr/share/applications/porthmos-gui.desktop
/usr/share/icons/hicolor/scalable/apps/porthmos-gui.svg
%dir /usr/share/doc/porthmos-gui
%license /usr/share/doc/porthmos-gui/copyright
SPEC
rpmbuild -bb --quiet --target "$arch" --define "_topdir $work/rpm" --define "_rpmdir $out" \
  --define "_rpmfilename porthmos-gui-$version-1.$arch.rpm" "$work/porthmos-gui.spec"
