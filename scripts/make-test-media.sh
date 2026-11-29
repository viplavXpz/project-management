#!/usr/bin/env bash
# Small media fixtures for the worker's pipeline tests and the browser suites (Plan 3, D23).
#
# Runs inside the worker image, which has exactly the tools production uses:
#
#   docker compose -f deploy/docker-compose.dev.yml run --rm --no-deps worker-test \
#       bash scripts/make-test-media.sh [section...]
#
# Sections: stills (more are added by the video and GLB tasks). With no argument every section
# runs. Output: web/tests/fixtures/media/. The files are committed (D23: under 3 MB in total), so
# re-run this only to change a fixture, and commit the result.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT="$ROOT/web/tests/fixtures/media"
mkdir -p "$OUT"

# ---------------------------------------------------------------------------------------------
# Stills (Task 10): JPG, PNG, TIFF, EXR and PSD for crates/worker/tests/image.rs.
# ---------------------------------------------------------------------------------------------

# Binary helpers for the hand-built PSDs (big-endian, as PSD is).
psd_byte() { printf "\\x$(printf %02x $(($1 & 255)))"; }
psd_be16() { psd_byte $(($1 >> 8)); psd_byte "$1"; }
psd_be32() { psd_be16 $((($1 >> 16) & 65535)); psd_be16 $(($1 & 65535)); }
psd_fill() { head -c "$1" /dev/zero | tr '\0' "\\$(printf %03o "$2")"; }

# make_psd OUT WIDTH HEIGHT MERGED R G B
# An 8-bit RGB PSD without layers whose composite ("merged") image is one colour. MERGED is the
# hasRealMergedData byte of the Version Info resource (1057): 1 = saved with Maximize
# Compatibility, 0 = without it (Photoshop then writes a blank composite, here white).
make_psd() {
  local out=$1 w=$2 h=$3 merged=$4 r=$5 g=$6 b=$7
  {
    printf '8BPS'; psd_be16 1; psd_fill 6 0                 # signature, version, reserved
    psd_be16 3; psd_be32 "$h"; psd_be32 "$w"; psd_be16 8; psd_be16 3   # channels, size, depth, RGB
    psd_be32 0                                              # colour mode data
    psd_be32 30                                             # image resources: one block
    printf '8BIM'; psd_be16 1057; psd_be16 0; psd_be32 17   # id, empty name, data length
    psd_be32 1; psd_byte "$merged"; psd_be32 0; psd_be32 0; psd_be32 1; psd_byte 0   # + pad
    psd_be32 0                                              # layer and mask information
    psd_be16 0                                              # raw image data, planar
    psd_fill $((w * h)) "$r"; psd_fill $((w * h)) "$g"; psd_fill $((w * h)) "$b"
  } > "$out"
}

make_stills() {
  local tmp
  tmp="$(mktemp -d)"
  # 64x32, left half red and right half blue, EXIF orientation 6 (display rotated 90 degrees
  # clockwise: red on top), plus an artist name and a GPS position that renditions must drop.
  oiiotool --create 64x32 3 --fill:color=1,0,0 32x32+0+0 --fill:color=0,0,1 32x32+32+0 \
    --attrib Orientation 6 --attrib Artist "Fixture Artist" \
    --attrib:type=rational[3] GPS:Latitude "52/1,22/1,0/1" --attrib GPS:LatitudeRef N \
    -o "$OUT/still-exif-rotated.jpg"
  # 48x40 RGBA: left half opaque green, right half fully transparent.
  oiiotool --create 48x40 4 --fill:color=0,1,0,1 24x40+0+0 -d uint8 -o "$OUT/still-alpha.png"
  # 40x30 16-bit RGB gradient.
  oiiotool --pattern fill:left=0.1,0.2,0.8:right=0.9,0.6,0.1 40x30 3 -d uint16 \
    -o "$OUT/still-16bit.tif"
  # 32x24 CMYK JPEG of pure sRGB red, with no ICC profile (the worker must assume CMYK).
  oiiotool --create 32x24 3 --fill:color=1,0,0 32x24+0+0 -d uint8 -o "$tmp/red.png"
  vips icc_transform "$tmp/red.png" "$OUT/still-cmyk.jpg[Q=95,keep=none]" cmyk \
    --input-profile srgb
  # 32x24 half-float RGB with values far above 1 (scene-linear HDR), so the standard and ACES
  # views give different pictures.
  oiiotool --pattern fill:topleft=0,0,0:topright=4,2,1:bottomleft=0.1,0.5,0.2:bottomright=8,8,8 \
    32x24 3 -d half -o "$OUT/still.exr"
  # 16x16 premultiplied RGBA EXR: left half red at 50 % alpha (stored 0.5,0,0,0.5), right half
  # opaque blue.
  oiiotool --create 16x16 4 --fill:color=0.5,0,0,0.5 8x16+0+0 --fill:color=0,0,1,1 8x16+8+0 \
    -d half -o "$OUT/still-alpha.exr"
  # PSDs: one saved with its composite (red), one without (blank composite, flag 0).
  make_psd "$OUT/still-composite.psd" 16 12 1 200 40 40
  make_psd "$OUT/still-no-composite.psd" 16 12 0 255 255 255
  rm -rf "$tmp"
  echo "stills written to $OUT"
}

# ---------------------------------------------------------------------------------------------

sections=("$@")
if [ ${#sections[@]} -eq 0 ]; then
  sections=(stills)
fi
for s in "${sections[@]}"; do
  case "$s" in
    stills) make_stills ;;
    *) echo "unknown section: $s" >&2; exit 2 ;;
  esac
done
