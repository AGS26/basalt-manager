#!/bin/sh
# Makes the AppImage: packaging/appimage.sh BINARY OUTPUT.AppImage
# It is the runtime of the AppImage project followed by a squashfs with the program: the same that `appimagetool` does. Magma
# opens the libraries of the desktop by itself, so there are none inside. Needs curl and mksquashfs (squashfs-tools).
set -eu

RUNTIME=https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64
RUNTIME_SHA256=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d

binary=$1
output=$2
here=$(dirname "$0")
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

curl -fsSL --retry 3 -o "$work/runtime" "$RUNTIME"
echo "$RUNTIME_SHA256  $work/runtime" | sha256sum -c - >/dev/null

app=$work/app
mkdir -p "$app/usr/bin" "$app/usr/share/licenses/magma"
install -m 755 "$binary" "$app/usr/bin/magma"
install -m 644 "$here/../LICENSE" "$here/../THIRD_PARTY_NOTICES.md" "$app/usr/share/licenses/magma/"
install -m 644 "$here/magma.desktop" "$app/magma.desktop"
install -m 644 "$here/../assets/magma-256.png" "$app/magma.png"
ln -s magma.png "$app/.DirIcon"
ln -s usr/bin/magma "$app/AppRun"

mksquashfs "$app" "$work/app.squashfs" -root-owned -noappend -quiet -no-progress -comp zstd -Xcompression-level 22 -b 1M >/dev/null
cat "$work/runtime" "$work/app.squashfs" > "$output"
chmod 755 "$output"
