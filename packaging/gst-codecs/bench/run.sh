#!/usr/bin/env bash
# The libgstcodecs bench in one command, from the Mac (needs uv for the charts).
#   run.sh nvidia <results dir> [docker host]          nvh264dec in the bench image, --gpus all
#   run.sh va <results dir> <ssh host> [docker host]   vah264dec on a SteamOS device with Playwake
# The docker host (default pc.lan) builds the patched library, the bench image
# and the streams. Results: frames.csv, summary.csv, *.png, report.md.
set -euo pipefail
target=$1; results=$2
case $target in
    nvidia) device=""; docker_host=${3:-pc.lan} ;;
    va) device=$3; docker_host=${4:-pc.lan} ;;
    *) echo "usage: run.sh nvidia|va <results dir> ..." >&2; exit 2 ;;
esac
here=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
remote=playwake-bench
tag=gstbench-$target-$$
ssh_q() { ssh -o BatchMode=yes -o ConnectTimeout=15 -o ServerAliveInterval=15 -o ServerAliveCountMax=4 "$@"; }

# Runs a job on a host inside tmux and waits for it, at most $3 seconds; stops it after that.
job() {
    local host=$1 command=$2 limit=$3 deadline=$((SECONDS + $3))
    ssh_q "$host" "rm -f /tmp/$tag.done; tmux new-session -d -s $tag \
        $(printf '%q' "($command) > /tmp/$tag.txt 2>&1; echo \$? > /tmp/$tag.done")"
    until ssh_q "$host" "test -f /tmp/$tag.done"; do
        if (( SECONDS > deadline )); then
            ssh_q "$host" "tmux kill-session -t =$tag" || true
            echo "$tag: no result after ${limit}s, stopped" >&2; exit 1
        fi
        sleep 10
    done
    ssh_q "$host" "tail -3 /tmp/$tag.txt; exit \$(cat /tmp/$tag.done)"
}

recipe=$(cat "$here/streams.sh" "$here/sps.py" "$here/bench.py" | shasum -a 256 | cut -d' ' -f1)
ssh_q "$docker_host" "mkdir -p $remote"
rsync -a --delete -e "ssh -o BatchMode=yes -o ConnectTimeout=15" "$here/../" "$docker_host:$remote/gst-codecs/"
job "$docker_host" "cd ~/$remote && bash gst-codecs/build.sh lib \
    && docker build -q -t playwake-gst-bench gst-codecs/bench >/dev/null \
    && if [ \"\$(cat streams/RECIPE 2>/dev/null)\" != $recipe ]; then
        docker run --rm -v \$PWD:/w playwake-gst-bench rm -rf /w/streams && mkdir streams \
        && docker run --rm -u \$(id -u):\$(id -g) -e HOME=/tmp -v \$PWD/gst-codecs/bench:/bench:ro \
            -v \$PWD/streams:/streams playwake-gst-bench bash /bench/streams.sh /bench /streams; fi" 3600

mkdir -p "$results"
if [[ $target == nvidia ]]; then
    job "$docker_host" "cd ~/$remote && mkdir -p $tag && docker run --rm --gpus all \
        -e NVIDIA_DRIVER_CAPABILITIES=all -e LD_LIBRARY_PATH=/opt/nvcodec/lib -u \$(id -u):\$(id -g) -e HOME=/tmp \
        -v \$PWD/gst-codecs/bench:/bench:ro -v \$PWD/streams:/streams:ro -v \$PWD/lib:/patched:ro \
        -v \$PWD/$tag:/results playwake-gst-bench \
        python3 /bench/bench.py run --decoder nvh264dec --streams /streams --patched /patched --out /results" 7200
    rsync -a "$docker_host:$remote/$tag/" "$results/"
    title="NVIDIA nvh264dec ($(ssh_q "$docker_host" nvidia-smi --query-gpu=name --format=csv,noheader | head -1))"
else
    ssh_q "$device" "pgrep -x playwake-media -a | grep -v menu-input && { echo 'a stream is running' >&2; exit 1; };
        mkdir -p /tmp/$tag/lib /tmp/$tag/streams"
    scp -q -3 "$docker_host:$remote/lib/libgstcodecs-1.0.so.0" "$device:/tmp/$tag/lib/"
    scp -q -3 "$docker_host:$remote/streams/*.h264" "$device:/tmp/$tag/streams/"
    scp -q "$here/bench.py" "$device:/tmp/$tag/"
    job "$device" "cd /tmp/$tag && GST_PLUGIN_PATH=\$HOME/.local/share/playwake/runtime/usr/lib/gstreamer-1.0 \
        python3 bench.py run --decoder vah264dec --streams streams --patched lib --out results" 7200
    rsync -a "$device:/tmp/$tag/results/" "$results/"
    title="VA vah264dec ($device)"
fi
uv run --quiet --with matplotlib python "$here/plot.py" "$results" "$title"
echo "report: $results/report.md"
