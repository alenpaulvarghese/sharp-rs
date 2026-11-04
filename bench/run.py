#!/usr/bin/env python3
"""Runs each scenario in fresh processes and prints a Markdown table of medians.

Usage: run.py [--runs N] [--images DIR] [--engines sharp-rs,image-rs,node]
"""
import argparse
import os
import platform
import statistics
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).parent
SCENARIOS = {
    "thumbnail-jpeg": "24 MP JPEG to 800 px JPEG",
    "thumbnail-png": "24 MP PNG to 800 px JPEG",
    "thumbnail-webp": "24 MP WebP to 800 px JPEG",
    "half-size": "24 MP JPEG to 3000 px JPEG",
    "rotate-resize": "24 MP JPEG, rotate, 800 px JPEG",
    "transcode": "24 MP PNG to full-size JPEG",
    "concurrent-16": "16 JPEG thumbnails at once",
    "concurrent-64": "64 JPEG thumbnails at once",
}
BYTES_PER_RSS_UNIT = 1 if platform.system() == "Darwin" else 1024


def measure(command):
    """Returns (seconds, output bytes, peak RSS in MB) for one fresh process."""
    process = subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
    stdout = process.stdout.read()
    _, status, usage = os.wait4(process.pid, 0)
    process.returncode = os.waitstatus_to_exitcode(status)
    if process.returncode != 0:
        raise SystemExit(f"{command} failed with {process.returncode}")
    seconds, size = stdout.split()
    return float(seconds), int(size), usage.ru_maxrss * BYTES_PER_RSS_UNIT / 1048576


def median_of(command, runs):
    results = [measure(command) for _ in range(runs)]
    return tuple(statistics.median(result[i] for result in results) for i in range(3))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--runs", type=int, default=5)
    parser.add_argument("--images", default=str(HERE / "images"))
    parser.add_argument("--engines", default="sharp-rs,image-rs,node")
    args = parser.parse_args()
    engines = args.engines.split(",")

    binary = os.environ.get("BENCH_BIN", str(HERE / "target/release/sharp-rs-bench"))
    commands = {
        "sharp-rs": lambda scenario: [binary, "sharp-rs", scenario, args.images],
        "image-rs": lambda scenario: [binary, "image-rs", scenario, args.images],
        "node": lambda scenario: ["node", str(HERE / "sharp.cjs"), scenario, args.images],
    }

    headers = [f"{engine} {unit}" for engine in engines for unit in ("MB", "s")]
    print("| Scenario | " + " | ".join(headers) + " | Output KB (" + ", ".join(engines) + ") |")
    print("| :--- | " + " | ".join("---:" for _ in headers) + " | ---: |")
    for scenario, description in SCENARIOS.items():
        cells, sizes = [], []
        for engine in engines:
            seconds, size, peak = median_of(commands[engine](scenario), args.runs)
            cells += [f"{peak:.0f}", f"{seconds:.2f}"]
            sizes.append(f"{size / 1024:.0f}")
        print(f"| {description} | " + " | ".join(cells) + " | " + ", ".join(sizes) + " |", flush=True)

    if "node" in engines:
        _, _, peak = median_of(commands["node"]("baseline"), args.runs)
        print(f"\nNode with sharp loaded and nothing else running: {peak:.0f} MB.")


if __name__ == "__main__":
    sys.exit(main())
