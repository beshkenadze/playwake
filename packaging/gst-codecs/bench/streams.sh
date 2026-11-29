#!/usr/bin/env bash
# Makes the bench's H.264 streams: 1080p60, 360 frames each. Runs inside the
# bench image (ffmpeg with x264, PyGObject). usage: streams.sh <bench dir> <out dir> [4k]
#   with 4k: only xbox-poc0 at 3840x2160, 60 and 120 fps (4k60-poc0, 4k120-poc0)
#   xbox-poc2      High, no B-frames, one reference frame, POC type 2, DPB of one frame
#   xbox-poc0      the same with POC type 0, as hardware encoders write it
#   baseline-novui constrained Baseline with POC type 0 and no VUI
#   bframes3       High with three B-frames and a B-pyramid: reordering
#   interlaced     High, MBAFF interlaced
#   loss-poc0      xbox-poc0 without five P-frames, as after packet loss
set -euo pipefail
bench=$1; out=$2; set=${3:-}
mkdir -p "$out"; cd "$out"
if [[ $set == 4k ]]; then
    for rate in 60 120; do
        ffmpeg -loglevel error -y -f lavfi -i "testsrc2=size=3840x2160:rate=$rate" -frames:v 360 -pix_fmt yuv420p \
            -c:v libx264 -preset veryfast -profile:v high -bf 16 -refs 1 \
            -x264-params keyint=600:scenecut=0:b-bias=-100:weightb=0:b-pyramid=none -f h264 raw.h264
        python3 "$bench/sps.py" raw.h264 "4k$rate-poc0.h264" max_num_ref_frames=1 max_num_reorder_frames=0 \
            max_dec_frame_buffering=1
        a=$(ffmpeg -loglevel error -i raw.h264 -f framemd5 - | grep -v '^#' | md5sum)
        b=$(ffmpeg -loglevel error -i "4k$rate-poc0.h264" -f framemd5 - | grep -v '^#' | md5sum)
        [[ $a == "$b" ]] || { echo "SPS rewrite changed the pictures of 4k$rate" >&2; exit 1; }
        rm raw.h264
    done
    sha256sum *.h264 | tee SHA256SUMS
    cat "$bench/streams.sh" "$bench/sps.py" "$bench/bench.py" | sha256sum | cut -d' ' -f1 > RECIPE
    exit 0
fi
src="-f lavfi -i testsrc2=size=1920x1080:rate=60 -frames:v 360 -pix_fmt yuv420p"
x264() { local name=$1; shift; ffmpeg -loglevel error -y $src -c:v libx264 -preset veryfast -threads 1 "$@" -f h264 "$name"; }
# A B-frame bias of -100 never picks a B-frame; bframes > 0 makes x264 write POC type 0.
x264 xbox-poc2.h264 -profile:v high -bf 0 -refs 1 -x264-params keyint=600:scenecut=0
x264 raw-poc0.h264 -profile:v high -bf 16 -refs 1 -x264-params keyint=600:scenecut=0:b-bias=-100:weightb=0:b-pyramid=none
x264 raw-baseline.h264 -bf 16 -refs 1 -coder 0 \
    -x264-params keyint=600:scenecut=0:b-bias=-100:weightb=0:weightp=0:8x8dct=0:b-pyramid=none
x264 bframes3.h264 -profile:v high -bf 3 -refs 3 -x264-params keyint=600:scenecut=0:b-pyramid=normal
x264 interlaced.h264 -profile:v high -bf 0 -refs 1 -flags +ildct+ilme -x264-params keyint=600:scenecut=0
# x264 counts reference frames for B-frames it never makes; the P-frames use one.
python3 "$bench/sps.py" raw-poc0.h264 xbox-poc0.h264 max_num_ref_frames=1 max_num_reorder_frames=0 \
    max_dec_frame_buffering=1
python3 "$bench/sps.py" raw-baseline.h264 baseline-novui.h264 profile_idc=66 constraint_set_flags=0xc0 \
    max_num_ref_frames=1 vui_parameters_present_flag=0
for pair in raw-poc0:xbox-poc0 raw-baseline:baseline-novui; do
    a=$(ffmpeg -loglevel error -i "${pair%%:*}.h264" -f framemd5 - | grep -v '^#' | md5sum)
    b=$(ffmpeg -loglevel error -i "${pair##*:}.h264" -f framemd5 - | grep -v '^#' | md5sum)
    [[ $a == "$b" ]] || { echo "SPS rewrite changed the pictures of ${pair##*:}" >&2; exit 1; }
done
rm raw-poc0.h264 raw-baseline.h264
python3 "$bench/bench.py" drop xbox-poc0.h264 loss-poc0.h264 120,121,240,241,242
for f in *.h264; do
    slices=$(ffmpeg -hide_banner -i "$f" -c copy -bsf:v trace_headers -f null - 2>&1 \
        | grep -E ' slice_type ' | awk '{print $NF}' | sort | uniq -c | tr -s ' ' | tr '\n' ' ')
    sps=$(ffmpeg -hide_banner -i "$f" -c copy -bsf:v trace_headers -f null - 2>&1 \
        | grep -E ' (profile_idc|pic_order_cnt_type|max_num_ref_frames|vui_parameters_present_flag|max_num_reorder_frames|max_dec_frame_buffering|frame_mbs_only_flag) ' \
        | awk '{print $(NF-3) "=" $NF}' | sort -u | tr '\n' ' ')
    echo "$f: $sps slice types: $slices"
done | tee streams.txt
sha256sum *.h264 | tee SHA256SUMS
cat "$bench/streams.sh" "$bench/sps.py" "$bench/bench.py" | sha256sum | cut -d' ' -f1 > RECIPE
