#!/usr/bin/env python3
"""Runs every scene of scenes.md, the programs in turns, and keeps every line.

    run.py --passes 5 --out /work/results/scenes.jsonl rust=/path/bench blood=/path/bench
    run.py --only kv ...        the scenes of one engine

Each pass gives each program a fresh folder, and the program that goes first
changes from pass to pass. Run it alone on the machine. table.py makes the
tables from the result.
"""

import argparse
import json
import os
import shutil
import subprocess
import sys

# Scene and its callers, in order: one that reads comes after the one that fills.
SCENES = [
    ("kv", "start-empty", 0),
    ("kv", "kv-fill", 0),
    ("kv", "start", 0),
    ("kv", "kv-get", 1),
    ("kv", "kv-get", 8),
    ("kv", "kv-get", 64),
    ("kv", "kv-get-big", 0),
    ("kv", "kv-set-os", 1),
    ("kv", "kv-set-os", 8),
    ("kv", "kv-set-os", 64),
    ("kv", "kv-set", 1),
    ("kv", "kv-set", 8),
    ("kv", "kv-set", 64),
    ("records", "records-append", 0),
    ("records", "records-list", 0),
    ("records", "records-count", 0),
    # Last: its events wait unpacked, and every read of the file goes past them.
    ("records", "records-one", 0),
    ("metrics", "metrics-ingest", 0),
    ("metrics", "metrics-read", 0),
    ("metrics", "metrics-sum", 0),
    ("search", "search-fill", 0),
    ("search", "search-one", 0),
    ("search", "search-three", 0),
    ("search", "search-typo", 0),
]


def run_scene(name, program, folder, scene, callers):
    env = dict(os.environ)
    # A Blood task in SQLite holds its thread, so there must be one a caller.
    if callers > 8 or scene == "kv-fill":
        env["BLOOD_THREADS"] = "64"
    # The port on the SQLite written in Blood, see on-bsqlite.sh.
    if name.startswith("bsqlite"):
        env["LD_LIBRARY_PATH"] = "/work/bsqlite/lib"
    # `name@kept` keeps the memory glibc would give back after each call, which
    # tells what the allocator does from what the language does.
    if name.endswith("@kept"):
        env.update(MALLOC_TRIM_THRESHOLD_="1000000000", MALLOC_TOP_PAD_="8000000", MALLOC_MMAP_THRESHOLD_="100000000")
    # The same scene, before anything was written.
    asked = "start" if scene == "start-empty" else scene
    command = [program, asked, folder] + ([str(callers)] if callers else [])
    done = subprocess.run(command, env=env, capture_output=True, text=True, timeout=600)
    if done.returncode != 0:
        return {"failed": done.stderr.strip()[-300:] or f"exit {done.returncode}"}
    return json.loads(done.stdout.strip().splitlines()[-1])


def main():
    options = argparse.ArgumentParser()
    options.add_argument("--passes", type=int, default=5)
    options.add_argument("--only", default="")
    options.add_argument("--out", required=True)
    options.add_argument("programs", nargs="+")
    options = options.parse_args()
    programs = [program.split("=", 1) for program in options.programs]
    os.makedirs(os.path.dirname(options.out), exist_ok=True)

    with open(options.out, "w") as out:
        for turn in range(options.passes):
            folders = {name: f"/work/measure/{name}" for name, _ in programs}
            for folder in folders.values():
                shutil.rmtree(folder, ignore_errors=True)
                os.makedirs(folder)
            for engine, scene, callers in SCENES:
                if options.only and engine not in options.only.split(","):
                    continue
                first = turn % len(programs)
                for name, path in programs[first:] + programs[:first]:
                    line = run_scene(name, path, folders[name], scene, callers)
                    line.update(engine=engine, scene=scene, callers=callers, program=name, turn=turn)
                    out.write(json.dumps(line) + "\n")
                    out.flush()
                    if "failed" in line:
                        print(f"{name} {scene} {callers}: {line['failed']}", file=sys.stderr)
            print(f"pass {turn + 1} of {options.passes} done", flush=True)


main()
