"""Splits a two-frame Annex B clip into one file per frame: <prefix>-1.bin, <prefix>-2.bin."""
import re
import sys

codec, clip, prefix = sys.argv[1:]
data = open(clip, "rb").read()
starts = [m.start() for m in re.finditer(b"\x00\x00\x01", data)]
def is_frame(at):
    header = data[at + 3]
    return (header & 0x1F) in (1, 5) if codec == "h264" else (header >> 1) & 0x3F < 32
frames = [at for at in starts if is_frame(at)]
assert len(frames) == 2, frames
second = frames[1] - 1 if data[frames[1] - 1] == 0 else frames[1]
open(f"{prefix}-1.bin", "wb").write(data[:second])
open(f"{prefix}-2.bin", "wb").write(data[second:])
