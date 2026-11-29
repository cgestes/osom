#!/usr/bin/env python3
"""Measure visible update intervals in portrait iOS Simulator recordings.

Pass one MP4 per swipe through an already-open Osom note. The lower part of the
note stays clear of the toolbar and the home indicator. FFmpeg measures changes
in its luminance so repeated frames and small H.264 artifacts are ignored.
"""

import argparse
from pathlib import Path
import statistics
import subprocess


def visible_intervals(video: Path) -> list[float]:
    filters = (
        "crop=iw:ih*0.46:0:ih*0.48,scale=240:210:out_range=full,format=yuv444p,"
        "signalstats,metadata=mode=print:key=lavfi.signalstats.YDIF:file=-"
    )
    command = [
        "ffmpeg", "-nostdin", "-v", "error", "-threads", "1", "-i", str(video),
        "-map", "0:v:0", "-filter_threads", "1", "-vf", filters, "-f", "null", "-",
    ]
    result = subprocess.run(command, capture_output=True, text=True, check=True)
    gaps = []
    previous_frame = previous_change = None
    for line in result.stdout.splitlines():
        if line.startswith("frame:"):
            timestamp = float(line.partition("pts_time:")[2].split()[0])
        elif line.startswith("lavfi.signalstats.YDIF="):
            # Simulator recordings can reset their clock partway through a swipe.
            # Joining the two timelines makes old and new frames appear to alternate.
            if previous_frame is not None and timestamp < previous_frame:
                previous_change = None
            elif float(line.partition("=")[2]) > 1.25:
                if previous_change is not None and timestamp > previous_change:
                    gaps.append((timestamp - previous_change) * 1000)
                previous_change = timestamp
            previous_frame = timestamp
    if len(gaps) < 2:
        raise ValueError(f"Too few visible updates in {video}")
    return gaps


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("videos", type=Path, nargs="+")
    args = parser.parse_args()
    gaps = [gap for video in args.videos for gap in visible_intervals(video)]
    p95 = statistics.quantiles(gaps, n=100, method="inclusive")[94]
    print(f"{len(gaps)} moving intervals across {len(args.videos)} recordings")
    print(f"Median {statistics.median(gaps):.1f} ms, p95 {p95:.1f} ms, "
          f"longest {max(gaps):.1f} ms")


if __name__ == "__main__":
    main()
