"""Compare periodic native runtime reports without inferring individual frame lows."""
import argparse
import json
import re
from datetime import datetime
from pathlib import Path
from statistics import mean, median

PRESENT = re.compile(r"over (\d+) frames: shortest [\d.]+ ms, median ([\d.]+), "
                     r"95th percentile ([\d.]+), 99th ([\d.]+), longest ([\d.]+)")
REPORT = re.compile(r"([\d.]+) fps, [\d.]+ ms/frame \(([\d.]+) ms preparing:.*?; "
                    r"([\d.]+) ms on the GPU.*?\), (\d+) draws/frame;.*?: (\d+) without"
                    r".*?\((\d+) being made.*?RAM (\d+) MB.*commit (\d+) MB")
CACHE = re.compile(r"shader_cache_hits=(\d+) shader_cache_misses=(\d+)")


LIMIT = re.compile(r"frame interval: effective render limit .*?title_us=(\d+) cap=(\d+)")
LEGACY_INTERVAL = re.compile(r"frame interval: asked by the title interval=([\d.]+)ms")
PROXY = re.compile(r"XeSS frame generation: ([\d.]+) presents a second, ([\d.]+) pictures shown")


def analyze(manifest, lower, upper):
    launch = json.loads(manifest.read_text(encoding="utf-8-sig"))
    env = launch["environment_overrides"]
    args = launch["arguments"]
    log = manifest.with_suffix("").with_suffix(".log")
    lines = log.read_text(encoding="utf-8", errors="replace").splitlines()
    result = {
        "session": log.stem,
        "fg": args[args.index("--framegen") + 1],
        "fg_backend": args[args.index("--fg-type") + 1] if "--fg-type" in args else None,
        "upscaler": env.get("LARP_UPSCALER", "runtime-default"),
        "quality": args[args.index("--dlss") + 1] if "--dlss" in args else None,
        "output": args[args.index("--res") + 1] if "--res" in args else None,
        "render_limit": ("uncapped" if env.get("LARP_FRAME_RATE") == "1000" else
                         env.get("LARP_FRAME_RATE") or (args[args.index("--fps") + 1] if "--fps" in args else "inherited")),
        "device_hung": any("device removed:" in line and "0x887a0006" in line.lower() for line in lines),
        "xess_fg_observed": any("XeSS frame generation: generating shown=" in line for line in lines),
        "switches": {k: env.get(k) for k in (
            "RDNA_SHARED_FLIGHT_HAZARDS", "RDNA2_HAZARD_INDEX",
            "RDNA_VBUFFER_NO_COUNTERS", "RDNA_NATIVE_INTEGER_LOWERING")},
        "errors": sum(" ERROR " in line for line in lines),
        "suspended": any("title: ending (suspended)" in line for line in lines),
        "vbuffer_variants": len(set(re.findall(r"\w+\.compute\.vbuffer\.dxil", "\n".join(lines)))),
    }
    rows = []
    present = last = row = None
    for line in lines:
        # These are the latest runtime observations, independent of the requested
        # launch options and of the draw-count filter on performance windows.
        if limit := LIMIT.search(line):
            result["title_interval_us"] = int(limit[1])
            result["reported_render_limit"] = "uncapped" if limit[2] == "0" else limit[2]
        elif interval := LEGACY_INTERVAL.search(line):
            result["title_interval_us"] = round(float(interval[1]) * 1000)
        if proxy := PROXY.search(line):
            result["last_xess_window"] = {
                "time": line.split()[0], "presents_per_second": float(proxy[1]),
                "pictures_per_second": float(proxy[2]),
            }
        if cache := CACHE.search(line):
            result["cache_hits_misses"] = list(map(int, cache.groups()))
        if match := PRESENT.search(line):
            present = match
        if match := REPORT.search(line):
            now = datetime.fromisoformat(line.split()[0])
            seconds = (now - last).total_seconds() if last else 0
            last = now
            row = None
            if ("cache_hits_misses" in result and present and lower <= int(match[4]) < upper):
                row = dict(zip(("fps", "prep", "wait", "draws", "dropped", "pending", "ram", "commit"),
                               map(float, match.groups())))
                row.update(zip(("intervals", "p50", "p95", "p99", "max"), map(float, present.groups())))
                row["seconds"] = seconds
                rows.append(row)
            present = None
        if row and "video memory as the system counts it, periodic" in line:
            if used := re.search(r"in use (\d+) MB", line):
                row["vram"] = int(used[1])
    result["windows"] = len(rows)
    if rows:
        result["means"] = {k: round(mean(r[k] for r in rows), 2)
                           for k in ("fps", "prep", "wait", "draws", "dropped", "pending")}
        result["median_window_ms"] = {k: median(r[k] for r in rows) for k in ("p50", "p95", "p99")}
        result["peaks"] = {k: max((r[k] for r in rows if k in r), default=None)
                           for k in ("max", "ram", "commit", "vram")}
        result["windows_over_100ms"] = sum(r["max"] > 100 for r in rows)
        result["estimated_seconds"] = round(sum(r["seconds"] for r in rows), 1)
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("logs", type=Path)
    parser.add_argument("--last", type=int, default=3)
    parser.add_argument("--min-draws", type=int, default=4000)
    parser.add_argument("--max-draws", type=int, default=1000000)
    options = parser.parse_args()
    paths = sorted(options.logs.glob("launcher-*.launch.json"), key=lambda p: p.stat().st_mtime)
    for path in paths[-options.last:]:
        print(json.dumps(analyze(path, options.min_draws, options.max_draws)))
