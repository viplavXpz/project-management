#!/usr/bin/env bash
# Small committed test media (Plan 3, D23), generated from lavfi so nothing third-party is
# shipped. Run it inside the worker image, which has the pinned tools, from the repository root:
#
#   docker run --rm -v "$PWD:/src" -w /src xp-test-worker-test bash scripts/make-test-media.sh
#
# Output: web/tests/fixtures/media/<section>/. Each section is one function; add a section by
# appending a function and calling it at the bottom (do not edit the other sections).
# The whole set stays under 3 MB.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$ROOT/web/tests/fixtures/media"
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

video_fixtures
du -sh "$OUT"
