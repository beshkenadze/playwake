#!/usr/bin/env python3
"""Turns a bench result directory (frames.csv, summary.csv) into PNG charts and report.md.

  uv run --with matplotlib python plot.py RESULT_DIR "title"
"""

import csv
import statistics
import sys
from collections import defaultdict
from pathlib import Path

import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt  # noqa: E402

VARIANTS = ("original", "patched")
COLORS = {"original": "#c0504d", "patched": "#4f81bd"}


def number(value):
    return float(value) if value not in ("", None) else None


def main():
    results, title = Path(sys.argv[1]), sys.argv[2]
    summary = list(csv.DictReader(open(results / "summary.csv")))
    frames = list(csv.DictReader(open(results / "frames.csv")))
    streams = sorted({row["stream"] for row in summary})
    runs = sorted({row["run"] for row in summary})

    def rows(stream, mode, variant):
        return [row for row in summary
                if (row["stream"], row["mode"], row["variant"]) == (stream, mode, variant)]

    def mean(stream, mode, variant, key):
        values = [number(row[key]) for row in rows(stream, mode, variant) if number(row[key]) is not None]
        return statistics.fmean(values) if values else None

    sequences = defaultdict(list)
    latencies = defaultdict(list)
    for row in frames:
        key = (row["stream"], row["mode"], row["variant"], row["run"])
        sequences[key].append(row["hash"])
        if row["mode"] == "live" and row["latency_ms"]:
            latencies[(row["stream"], row["variant"], row["run"])].append(float(row["latency_ms"]))

    # Latency per stream: median bar, p95 and max markers.
    fig, ax = plt.subplots(figsize=(10, 4.5))
    width = 0.38
    for offset, variant in zip((-width / 2, width / 2), VARIANTS):
        xs = [i + offset for i in range(len(streams))]
        med = [mean(s, "live", variant, "median_ms") or 0 for s in streams]
        p95 = [mean(s, "live", variant, "p95_ms") or 0 for s in streams]
        top = [mean(s, "live", variant, "max_ms") or 0 for s in streams]
        ax.bar(xs, med, width, color=COLORS[variant], label=f"{variant}: median")
        ax.scatter(xs, p95, marker="_", s=300, color="black", zorder=3, label="p95" if variant == "patched" else None)
        ax.scatter(xs, top, marker="x", color="black", zorder=3, label="max" if variant == "patched" else None)
    ax.set_xticks(range(len(streams)), streams, rotation=15)
    ax.set_ylabel("decoder in → out, ms")
    ax.set_title(f"{title}: decoder latency, live source at the stream's rate")
    ax.axhline(1000 / 60, color="grey", linestyle=":", linewidth=1)
    ax.text(len(streams) - 0.5, 1000 / 60, "one frame at 60 fps", va="bottom", ha="right", color="grey")
    ax.legend()
    fig.tight_layout()
    fig.savefig(results / "latency.png", dpi=120)

    # Latency of every frame of the stream most like Xbox.
    xbox = next((s for s in streams if s.startswith(("xbox-poc0", "4k120"))), streams[0])
    fig, ax = plt.subplots(figsize=(10, 3.5))
    for variant in VARIANTS:
        values = latencies.get((xbox, variant, runs[0]), [])
        ax.plot(values, color=COLORS[variant], label=variant, linewidth=1)
    ax.set_xlabel("frame")
    ax.set_ylabel("ms")
    ax.set_title(f"{title}: {xbox}, latency of each frame")
    ax.legend()
    fig.tight_layout()
    fig.savefig(results / "latency-frames.png", dpi=120)

    # Throughput without pacing.
    fig, axes = plt.subplots(1, 3, figsize=(15, 4), sharey=True)
    for ax, mode in zip(axes, ("live-max", "live-max-sysmem", "normal")):
        for offset, variant in zip((-width / 2, width / 2), VARIANTS):
            ax.bar([i + offset for i in range(len(streams))],
                   [mean(s, mode, variant, "fps") or 0 for s in streams], width,
                   color=COLORS[variant], label=variant)
        ax.set_xticks(range(len(streams)), streams, rotation=20)
        ax.set_title(f"{mode}: frames per second")
    axes[0].legend()
    fig.suptitle(title)
    fig.tight_layout()
    fig.savefig(results / "throughput.png", dpi=120)

    def complete(stream, variant, run):
        """Every frame came out of a run that ended without an error."""
        found = [row for row in rows(stream, "live", variant) if row["run"] == run]
        return bool(found) and not found[0]["error"] and found[0]["frames_in"] == found[0]["frames_out"]

    def same(stream, left, right):
        a, b = sequences.get((stream, "live") + left), sequences.get((stream, "live") + right)
        return "yes" if a and a == b and complete(stream, *left) and complete(stream, *right) else "NO"

    lines = [f"# {title}", "",
             "Decoder latency: time from a frame entering the decoder to the decoded frame leaving it",
             "(pad probes), live source paced at the stream's frame rate, first 5 frames left out. Throughput: no pacing.",
             "Same frames: every output frame's MD5, in output order, equal between the two libraries",
             f"(and between runs {', '.join(runs)}), every frame out and no error. Throughput, CPU and GPU:",
             "first frame into the decoder to last frame out of it, no hashing; frames stay in GPU memory,",
             "except live-max-sysmem, which copies every frame to memory as NV12.", "",
             "![latency](latency.png)", "", "![latency per frame](latency-frames.png)", "",
             "![throughput](throughput.png)", "",
             "| stream | frames in/out (orig, patched) | median ms orig → patched | p95 ms | max ms "
             "| same frames | runs agree | fps live-max | fps live-max-sysmem | fps normal "
             "| CPU % live-max | GPU % live-max |",
             "|---|---|---|---|---|---|---|---|---|---|---|---|"]
    for s in streams:
        def pair(mode, key, digits=1):
            values = [mean(s, mode, v, key) for v in VARIANTS]
            return " → ".join("—" if v is None else f"{v:.{digits}f}" for v in values)
        counts = ", ".join(f"{rows(s, 'live', v)[0]['frames_in']}/{rows(s, 'live', v)[0]['frames_out']}"
                           for v in VARIANTS if rows(s, "live", v))
        agree = all(same(s, (v, runs[0]), (v, r)) == "yes" for v in VARIANTS for r in runs)
        lines.append(
            f"| {s} | {counts} | {pair('live', 'median_ms', 2)} | {pair('live', 'p95_ms', 2)} | "
            f"{pair('live', 'max_ms', 2)} | {same(s, ('original', runs[0]), ('patched', runs[0]))} | "
            f"{'yes' if agree else 'NO'} | {pair('live-max', 'fps', 0)} | {pair('live-max-sysmem', 'fps', 0)} | "
            f"{pair('normal', 'fps', 0)} | "
            f"{pair('live-max', 'cpu_pct')} | {pair('live-max', 'gpu_busy')} |")
    libraries = sorted({(row["variant"], row["codecs"]) for row in summary})
    errors = sorted({(row["stream"], row["mode"], row["variant"], row["error"]) for row in summary if row["error"]})
    lines += ["", "Loaded libgstcodecs: " + "; ".join(f"{v}: `{c}`" for v, c in libraries)]
    if errors:
        lines += ["", "Errors:"] + [f"- {s} {m} {v}: {e}" for s, m, v, e in errors]
    (results / "report.md").write_text("\n".join(lines) + "\n")


if __name__ == "__main__":
    main()
