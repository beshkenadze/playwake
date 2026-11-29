#!/usr/bin/env python3
"""Bench: GStreamer's H.264 decoder with the original and the patched libgstcodecs.

Runs on the device under test with the system's python3, PyGObject and ffprobe.

  bench.py run --decoder vah264dec --streams DIR --patched DIR --out DIR [--runs 2]
      every stream in DIR (*.h264), with each libgstcodecs, in three modes:
        live             live source paced at the stream's rate: decoder latency, MD5 of every frame
        live-max         live source, no pacing, frames stay in GPU memory: throughput, low-latency path on
        live-max-sysmem  the same with every frame copied to memory as NV12
        normal           non-live source, no pacing, GPU memory: throughput without the low-latency path
      writes frames.csv and summary.csv to --out
  bench.py drop IN OUT N,N,...   copies an Annex B stream without the given access units
  bench.py measure ...           one run, used by "run"

Input timestamps follow the presentation order (from ffprobe), as an RTP stream
carries them, so a reordering decoder keeps one timestamp per frame.
"""

import argparse
import csv
import hashlib
import json
import os
import resource
import shutil
import statistics
import subprocess
import sys
import threading
import time

WARMUP = 5
MODES = ("live", "live-max", "live-max-sysmem", "normal")


def gst():
    import gi
    gi.require_version("Gst", "1.0")
    gi.require_version("GstApp", "1.0")
    from gi.repository import Gst, GstApp  # noqa: F401 (GstApp gives appsink its methods)
    Gst.init(None)
    return Gst


def access_units(Gst, path):
    """The stream's access units as (bytes, is_key_frame) in decoding order, split by h264parse."""
    pipeline = Gst.parse_launch(
        f'filesrc location="{path}" ! h264parse ! '
        "video/x-h264,stream-format=byte-stream,alignment=au ! appsink name=sink sync=false")
    sink = pipeline.get_by_name("sink")
    pipeline.set_state(Gst.State.PLAYING)
    units = []
    while True:
        sample = sink.try_pull_sample(10 * Gst.SECOND)
        if sample is None:
            break
        buffer = sample.get_buffer()
        ok, info = buffer.map(Gst.MapFlags.READ)
        units.append((bytes(info.data), not buffer.has_flags(Gst.BufferFlags.DELTA_UNIT)))
        buffer.unmap(info)
    pipeline.set_state(Gst.State.NULL)
    return units


def frame_rate(units):
    """The stream's frame rate from its SPS: time_scale / (2 * num_units_in_tick), 60 without timing."""
    sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
    import sps
    data = units[0][0]
    for start in (m + 3 for m in range(len(data) - 3) if data[m:m + 3] == b"\x00\x00\x01"):
        if data[start] & 0x1F == 7:
            end = data.find(b"\x00\x00\x01", start)
            fields = {name: value for name, _kind, value in
                      sps.parse(sps.unescape(data[start + 1:end if end > 0 else len(data)]))}
            if fields.get("timing_info_present_flag"):
                return fields["time_scale"] / (2 * fields["num_units_in_tick"])
    return 60.0


def presentation_ranks(path, count):
    """Each access unit's place in presentation order, by ffprobe's decode of the same file."""
    def entries(section, field):
        probe = subprocess.run(["ffprobe", "-v", "error", "-show_entries", f"{section}={field}", "-of", "json",
                                path], capture_output=True, text=True, timeout=300, check=True)
        return [int(entry[field]) for entry in json.loads(probe.stdout).get(section + "s", []) if field in entry]

    packets = entries("packet", "pos")
    frames = entries("frame", "pkt_pos")
    if len(packets) != count or sorted(frames) != sorted(packets):
        raise SystemExit(f"{path}: ffprobe sees {len(packets)} packets and {len(frames)} frames, "
                         f"h264parse {count} access units")
    shown = {pos: rank for rank, pos in enumerate(frames)}
    return [shown[pos] for pos in packets]


class GpuBusy:
    """Samples the load of the GPU that decodes: NVDEC through nvidia-smi, else AMD's sysfs counter."""

    def __init__(self, decoder):
        self.samples = []
        self.stop = threading.Event()
        self.smi = shutil.which("nvidia-smi") if decoder.startswith("nv") else None
        cards = sorted(os.listdir("/sys/class/drm")) if os.path.isdir("/sys/class/drm") else []
        self.sysfs = None if decoder.startswith("nv") else next(
            (f"/sys/class/drm/{c}/device/gpu_busy_percent" for c in cards
             if os.path.exists(f"/sys/class/drm/{c}/device/gpu_busy_percent")), None)
        self.thread = threading.Thread(target=self.run, daemon=True)

    def run(self):
        while not self.stop.is_set():
            try:
                if self.sysfs:
                    with open(self.sysfs) as f:
                        self.samples.append(float(f.read()))
                elif self.smi:
                    out = subprocess.run([self.smi, "--query-gpu=utilization.decoder",
                                          "--format=csv,noheader,nounits"],
                                         capture_output=True, text=True, timeout=2).stdout
                    self.samples.append(float(out.split()[0]))
            except (OSError, ValueError, IndexError, subprocess.TimeoutExpired):
                pass
            self.stop.wait(0.05)

    def __enter__(self):
        if self.sysfs or self.smi:
            self.thread.start()
        return self

    def __exit__(self, *_):
        self.stop.set()
        if self.thread.is_alive():
            self.thread.join(5)

    def mean(self):
        return round(statistics.fmean(self.samples), 1) if self.samples else ""


def codecs_library():
    """The libgstcodecs this process loaded."""
    with open("/proc/self/maps") as maps:
        return next((line.split()[-1] for line in maps if "libgstcodecs" in line), "")


def measure(args):
    Gst = gst()
    units = access_units(Gst, args.stream)
    ranks = presentation_ranks(args.stream, len(units))
    live = args.mode != "normal"
    paced = args.mode == "live"
    hashed = args.mode == "live"
    memory = "video/x-raw,format=NV12 ! " if args.mode in ("live", "live-max-sysmem") else ""
    pipeline = Gst.parse_launch(
        f"appsrc name=src is-live={'true' if live else 'false'} format=time "
        "caps=video/x-h264,stream-format=byte-stream,alignment=au ! h264parse ! "
        f"{args.decoder} name=dec ! {memory}appsink name=sink sync=false")
    src, sink, dec = (pipeline.get_by_name(name) for name in ("src", "sink", "dec"))
    entered, left, order = {}, {}, []

    def probe(store):
        def on_buffer(_pad, info):
            store.setdefault(info.get_buffer().pts, time.monotonic())
            return Gst.PadProbeReturn.OK
        return on_buffer

    dec.get_static_pad("sink").add_probe(Gst.PadProbeType.BUFFER, probe(entered))
    dec.get_static_pad("src").add_probe(Gst.PadProbeType.BUFFER, probe(left))

    def pull():
        while True:
            sample = sink.try_pull_sample(30 * Gst.SECOND)
            if sample is None:
                return
            buffer = sample.get_buffer()
            digest = ""
            if hashed:
                ok, info = buffer.map(Gst.MapFlags.READ)
                digest = hashlib.md5(info.data).hexdigest()
                buffer.unmap(info)
            order.append((buffer.pts, digest))

    puller = threading.Thread(target=pull, daemon=True)
    pipeline.set_state(Gst.State.PLAYING)
    puller.start()
    fps = frame_rate(units)
    duration = int(Gst.SECOND / fps)
    usage = resource.getrusage(resource.RUSAGE_SELF)
    with GpuBusy(args.decoder) as gpu:
        start = time.monotonic()
        for index, (data, _key) in enumerate(units):
            if paced:
                delay = start + index / fps - time.monotonic()
                if delay > 0:
                    time.sleep(delay)
            buffer = Gst.Buffer.new_wrapped(data)
            buffer.pts = ranks[index] * duration
            buffer.duration = duration
            src.emit("push-buffer", buffer)
        src.emit("end-of-stream")
        message = pipeline.get_bus().timed_pop_filtered(
            120 * Gst.SECOND, Gst.MessageType.EOS | Gst.MessageType.ERROR)
    puller.join(30)
    pipeline.set_state(Gst.State.NULL)
    used = resource.getrusage(resource.RUSAGE_SELF)
    error = ""
    if message is None:
        error = "timeout"
    elif message.type == Gst.MessageType.ERROR:
        error = message.parse_error()[0].message
    # The decoder's own time: first frame in to last frame out.
    busy = (max(left.values()) - min(entered.values())) if left and entered else 0
    latencies = {pts: (left[pts] - entered[pts]) * 1000 for pts in left if pts in entered}
    json.dump({
        "frames_in": len(units),
        "frames_out": len(order),
        "error": error,
        "busy_s": busy,
        "cpu_s": (used.ru_utime + used.ru_stime) - (usage.ru_utime + usage.ru_stime),
        "gpu_busy": gpu.mean(),
        "codecs": codecs_library(),
        "frames": [{"pts": pts, "hash": digest, "latency_ms": latencies.get(pts)} for pts, digest in order],
    }, sys.stdout)


def percentile(values, share):
    ordered = sorted(values)
    return ordered[min(len(ordered) - 1, int(share * len(ordered)))] if ordered else ""


def run(args):
    os.makedirs(args.out, exist_ok=True)
    streams = sorted(name for name in os.listdir(args.streams) if name.endswith(".h264"))
    patched = os.path.realpath(args.patched)
    variants = {"original": "", "patched": patched}
    with open(os.path.join(args.out, "frames.csv"), "w", newline="") as frames_file, \
            open(os.path.join(args.out, "summary.csv"), "w", newline="") as summary_file:
        frames = csv.writer(frames_file)
        frames.writerow(["stream", "variant", "mode", "run", "index", "pts", "latency_ms", "hash"])
        summary = csv.writer(summary_file)
        summary.writerow(["stream", "variant", "mode", "run", "frames_in", "frames_out", "median_ms",
                          "p95_ms", "max_ms", "fps", "cpu_pct", "gpu_busy", "codecs", "error"])
        for run_index in range(1, args.runs + 1):
            for stream in streams:
                for mode in MODES:
                    for variant, lib in variants.items():
                        env = dict(os.environ)
                        env["LD_LIBRARY_PATH"] = ":".join(
                            path for path in (lib, os.environ.get("LD_LIBRARY_PATH", "")) if path)
                        env["GST_REGISTRY"] = f"/tmp/gst-bench-registry-{variant}.bin"
                        result = subprocess.run(
                            [sys.executable, os.path.abspath(__file__), "measure", "--decoder", args.decoder,
                             "--stream", os.path.join(args.streams, stream), "--mode", mode],
                            env=env, capture_output=True, text=True, timeout=600)
                        if result.returncode != 0:
                            raise SystemExit(f"{stream} {mode} {variant}: {result.stderr.strip()[-2000:]}")
                        data = json.loads(result.stdout)
                        loaded_patched = os.path.realpath(data["codecs"]).startswith(patched + os.sep)
                        if loaded_patched != (variant == "patched"):
                            raise SystemExit(f"{variant} run loaded {data['codecs']}")
                        latencies = [frame["latency_ms"] for frame in data["frames"][WARMUP:]
                                     if frame["latency_ms"] is not None]
                        if mode == "live":
                            for index, frame in enumerate(data["frames"]):
                                frames.writerow([stream, variant, mode, run_index, index, frame["pts"],
                                                 "" if frame["latency_ms"] is None
                                                 else round(frame["latency_ms"], 3), frame["hash"]])
                        busy = data["busy_s"]
                        summary.writerow([
                            stream, variant, mode, run_index, data["frames_in"], data["frames_out"],
                            round(statistics.median(latencies), 3) if latencies else "",
                            round(percentile(latencies, 0.95), 3) if latencies else "",
                            round(max(latencies), 3) if latencies else "",
                            round(data["frames_out"] / busy, 1) if busy else "",
                            round(100 * data["cpu_s"] / busy, 1) if busy else "",
                            data["gpu_busy"], data["codecs"], data["error"]])
                        print(f"run {run_index} {stream} {mode} {variant}: {data['frames_out']}/"
                              f"{data['frames_in']} frames, codecs {data['codecs']}", flush=True)


def drop(args):
    Gst = gst()
    skip = {int(index) for index in args.indices.split(",")}
    with open(args.output, "wb") as out:
        for index, (data, key) in enumerate(access_units(Gst, args.input)):
            if index in skip:
                assert not key, f"access unit {index} is a key frame"
                continue
            out.write(data)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    one = commands.add_parser("measure")
    one.add_argument("--decoder", required=True)
    one.add_argument("--stream", required=True)
    one.add_argument("--mode", choices=MODES, required=True)
    one.set_defaults(handler=measure)
    every = commands.add_parser("run")
    every.add_argument("--decoder", required=True)
    every.add_argument("--streams", required=True)
    every.add_argument("--patched", required=True, help="directory with the patched libgstcodecs-1.0.so.0")
    every.add_argument("--out", required=True)
    every.add_argument("--runs", type=int, default=2)
    every.set_defaults(handler=run)
    cut = commands.add_parser("drop")
    cut.add_argument("input")
    cut.add_argument("output")
    cut.add_argument("indices")
    cut.set_defaults(handler=drop)
    args = parser.parse_args()
    args.handler(args)


if __name__ == "__main__":
    main()
