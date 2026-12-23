#!/usr/bin/env python3
"""Makes the tables from what run.py kept: table.py scenes.jsonl [base program]

A cell is the median of the passes and, in brackets, the least and the most.
"""

import json
import statistics
import sys
from collections import defaultdict


def shown(value):
    if value >= 1_000_000:
        return f"{value / 1_000_000:.2f}M"
    if value >= 10_000:
        return f"{value / 1000:.0f}k"
    if value >= 1000:
        return f"{value / 1000:.1f}k"
    return f"{value:.0f}" if value >= 100 else f"{value:.3g}"


def cell(values):
    if not values:
        return "–"
    return f"{shown(statistics.median(values))} ({shown(min(values))}–{shown(max(values))})"


def print_table(rows):
    widths = [max(len(row[i]) for row in rows) for i in range(len(rows[0]))]
    for number, row in enumerate(rows):
        print("| " + " | ".join(text.ljust(width) for text, width in zip(row, widths)) + " |")
        if number == 0:
            print("|" + "|".join("-" * (width + 2) for width in widths) + "|")
    print()


def main():
    lines = [json.loads(line) for line in open(sys.argv[1])]
    programs = list(dict.fromkeys(line["program"] for line in lines))
    base = sys.argv[2] if len(sys.argv) > 2 else programs[0]
    scenes = list(dict.fromkeys((line["scene"], line["callers"]) for line in lines))
    found = defaultdict(list)
    for line in lines:
        if "failed" not in line:
            for field, value in line.items():
                if isinstance(value, (int, float)):
                    found[line["scene"], line["callers"], line["program"], field].append(value)

    def table(title, field, scale=1.0):
        print(f"### {title}\n")
        rows = [["Scene"] + programs + [f"{program} / {base}" for program in programs if program != base]]
        for scene, callers in scenes:
            values = {p: [v * scale for v in found[scene, callers, p, field]] for p in programs}
            if not any(any(v) for v in values.values()):
                continue
            row = [f"{scene}, {callers} callers" if callers else scene] + [cell(values[p]) for p in programs]
            for program in programs:
                if program != base:
                    both = values[program] and values[base] and statistics.median(values[base])
                    row.append(f"{statistics.median(values[program]) / both:.2f}" if both else "–")
            rows.append(row)
        print_table(rows)

    table("Things done a second, more is better", "per_second")
    table("One call, median, µs, less is better", "p50_us")
    table("One call, p99, µs, less is better", "p99_us")
    table("Memory at the end, MiB", "rss_kb", 1 / 1024)
    table("Memory at its peak, MiB", "peak_kb", 1 / 1024)
    table("File, MiB", "file_bytes", 1 / 1_048_576)

    print("### Checks that differ\n")
    differ = False
    for scene, callers in scenes:
        # A scene that runs for five seconds does as much as it can.
        checks = {p: sorted(set(found[scene, callers, p, "check"])) for p in programs}
        if len({str(c) for c in checks.values() if c}) > 1:
            differ = True
            print(f"- {scene} {callers or ''}: {checks}")
    print("" if differ else "None.")


main()
