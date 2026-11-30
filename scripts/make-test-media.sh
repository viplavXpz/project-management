#!/usr/bin/env bash
# Small media fixtures for the worker's pipeline tests and the browser suites (Plan 3, D23).
#
# Runs inside the worker image, which has exactly the tools production uses:
#
#   docker compose -f deploy/docker-compose.dev.yml run --rm --no-deps worker-test \
#       bash scripts/make-test-media.sh [section...]
#
# Sections: stills, video, glb. With no argument every section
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

FF=(ffmpeg -nostdin -hide_banner -loglevel error -y)

# ---------------------------------------------------------------------------------------------
# Video (Task 9). Every source is luma-coded: frame N is a flat grey of luma 16 + mod(N*37, 220)
# (inside the studio range, which proxies keep), so a frame of a proxy can be matched to its
# source frame by its average luma (signalstats YAVG).
# 320x180 (or 180x320), about 2 s each.
# ---------------------------------------------------------------------------------------------
video_fixtures() {
  local dir="$OUT/video"
  mkdir -p "$dir"
  luma() { # size rate duration
    echo "color=c=gray:s=$1:r=$2:d=$3,format=yuv420p,geq=lum='16+mod(N*37\,220)':cb=128:cr=128"
  }

  # 23.976 fps H.264 with B-frames, AAC audio (mono, 44.1 kHz: the proxy must resample).
  "${FF[@]}" -f lavfi -i "$(luma 320x180 24000/1001 2)" \
    -f lavfi -i "sine=frequency=440:sample_rate=44100:duration=2" \
    -c:v libx264 -preset veryfast -crf 30 -bf 3 -g 48 -pix_fmt yuv420p \
    -c:a aac -b:a 48k -ac 1 -shortest -map_metadata -1 \
    "$dir/luma_23976_bframes.mp4"

  # 25 fps ProRes 422 (10-bit 4:2:2) in a MOV.
  "${FF[@]}" -f lavfi -i "$(luma 320x180 25 2)" \
    -c:v prores_ks -profile:v 2 -pix_fmt yuv422p10le -map_metadata -1 \
    "$dir/luma_25_prores.mov"

  # 29.97 fps H.264 with B-frames in a MOV: the muxer writes an edit list (elst) for the
  # B-frame delay, so the first presented frame is not the first sample.
  "${FF[@]}" -f lavfi -i "$(luma 320x180 30000/1001 2)" \
    -c:v libx264 -preset veryfast -crf 30 -bf 2 -g 30 -pix_fmt yuv420p -map_metadata -1 \
    -f mov "$dir/luma_2997_editlist.mov"

  # A 9:16 vertical cut, 24 fps.
  "${FF[@]}" -f lavfi -i "$(luma 180x320 24 2)" \
    -c:v libx264 -preset veryfast -crf 30 -pix_fmt yuv420p -map_metadata -1 \
    "$dir/vertical_9x16_24.mp4"

  # A phone-style rotated file: coded 320x180 with a 90-degree display matrix (shown 180x320).
  "${FF[@]}" -display_rotation:v:0 90 -i "$dir/luma_23976_bframes.mp4" -c copy -an \
    "$dir/rotated_90.mp4"

  # HDR: 10-bit H.264 tagged BT.2020 / PQ (SMPTE 2084), 1 s.
  "${FF[@]}" -f lavfi \
    -i "testsrc2=s=320x180:r=25:d=1,format=yuv420p10le,setparams=color_primaries=bt2020:color_trc=smpte2084:colorspace=bt2020nc" \
    -c:v libx264 -preset veryfast -crf 30 -pix_fmt yuv420p10le \
    -color_primaries bt2020 -color_trc smpte2084 -colorspace bt2020nc -map_metadata -1 \
    "$dir/hdr_pq_25.mp4"
}


# ---------------------------------------------------------------------------------------------
# GLB (Task 11): generated by its own Node script (glTF-Transform and sharp).
# ---------------------------------------------------------------------------------------------
make_glb() { node "$ROOT/scripts/make-test-glb.mjs" "$OUT"; }

# ---------------------------------------------------------------------------------------------

sections=("$@")
if [ ${#sections[@]} -eq 0 ]; then
  sections=(stills video glb)
fi
for s in "${sections[@]}"; do
  case "$s" in
    stills) make_stills ;;
    video) video_fixtures ;;
    glb) make_glb ;;
    *) echo "unknown section: $s" >&2; exit 2 ;;
  esac
done
