#!/bin/bash
# Builds our repaired copy of neatvnc, the library wayvnc sends its pictures with. No sudo: it goes to
# ~/.local/share/remote-desktop/lib and only the remote desktop uses it (see start-wayvnc), and only while
# the system has this same version. What the patch changes:
#   * the picture could stop for good on a fast line (fixed by the author after 1.0.3: any1/neatvnc#204)
#   * dark colours came out too bright in video (the chip was told to convert from one tone curve to another)
#   * light while moving, sharp when still: a big change goes out at about half the size, and whatever has
#     held still for a tenth of a second is sent again in full quality, a quarter of the screen at a time
# Needs: gcc, pkg-config, the headers of aml, pixman, libdrm, mesa (gbm), ffmpeg and libjpeg-turbo (Arch has them
# with the packages), and meson with ninja, or uv, which fetches both for this one build.
set -euo pipefail
VER="1.0.3"
SHA256="7a54d1b950f8898ea4be0f9b0e0d3ab4065812a8f6517707a8e02a384fe9af4a"
SRC="$(cd "$(dirname "$0")" && pwd)"
OUT="${1:-$HOME/.local/share/remote-desktop/lib/neatvnc-$VER}"
have="$(readlink -f /usr/lib/libneatvnc.so.1 2>/dev/null || true)"
case "$have" in *.so.$VER) ;; *) echo "The system has ${have:-no neatvnc}, this patch is for $VER: nothing built."; exit 3 ;; esac
if command -v meson >/dev/null && command -v ninja >/dev/null; then meson=(meson)
elif command -v uvx >/dev/null; then meson=(uvx --from meson --with ninja meson)
else echo "Missing: meson and ninja (or uv)"; exit 1; fi
W="$(mktemp -d)"; trap 'rm -rf "$W"' EXIT
curl -fsSL -o "$W/src.tar.gz" "https://github.com/any1/neatvnc/archive/refs/tags/v$VER.tar.gz"
echo "$SHA256  $W/src.tar.gz" | sha256sum -c --quiet -
mkdir "$W/src"; tar -xzf "$W/src.tar.gz" -C "$W/src" --strip-components=1
patch -s -d "$W/src" -p1 < "$SRC/remote-desktop.patch"
# without logins and encryption of its own: wayvnc listens on a private socket here, the bridge does both
"${meson[@]}" setup "$W/build" "$W/src" --buildtype=release -Dtls=disabled -Dnettle=disabled -Dh264=enabled -Djpeg=enabled -Dgbm=enabled >"$W/log" 2>&1 \
  && "${meson[@]}" compile -C "$W/build" >>"$W/log" 2>&1 || { tail -n 30 "$W/log"; exit 1; }
mkdir -p "$OUT"
install -m 644 "$W/build/libneatvnc.so.$VER" "$OUT/libneatvnc.so.1.new" && mv "$OUT/libneatvnc.so.1.new" "$OUT/libneatvnc.so.1"
LD_LIBRARY_PATH="$OUT" wayvnc --version >/dev/null && echo "Built: $OUT/libneatvnc.so.1"
