#!/usr/bin/env python3
"""Times what a programmer waits for, in Rust and in Blood, on the same steps.

    builds.py --passes 5 --out /work/results/builds.json

Both work on a copy in /work, since the checkout lies on a slow Windows folder.
The Rust is cut to the four engines that are ported. It still holds more code
than the port does, so the table also needs the lines of each: count.sh.

An edit changes one function of kv that both have. A new test is one more test
beside the others. Each step ends when the tests it runs have passed.
"""

import argparse
import json
import os
import re
import resource
import shutil
import statistics
import subprocess
import time

ENGINES = "kv,records,metrics,search"
RUST = "/work/builds/rust"
BLOOD = "/work/lanes/all"
JOBS = "12"

RUST_EDIT = f"{RUST}/crates/tinystore/src/kv/bucket.rs"
RUST_PLACE = "    pub(crate) fn raced(&self, key: &str) -> Error {\n"
RUST_TESTS = f"{RUST}/crates/tinystore/src/kv/value_tests.rs"
# Every set goes through it, so the program and most of the tests need it again.
BLOOD_EDIT = f"{BLOOD}/kv/put.blood"
BLOOD_PLACE = "    let version = revision.next()\n"
BLOOD_TESTS = f"{BLOOD}/kv/value_tests.blood"

number = 1000


def fresh():
    global number
    number += 1
    return number


def write(path, text):
    with open(path, "w") as file:
        file.write(text)


class Rust:
    name = "rust"

    def prepare(self):
        # A target folder of its own, or "from nothing" finds another's work.
        os.environ["CARGO_TARGET_DIR"] = f"{RUST}/target"
        shutil.rmtree(RUST, ignore_errors=True)
        os.makedirs(RUST)
        for part in ["Cargo.toml", "Cargo.lock", ".cargo", "crates", "testdata", "protocol", "blood/bench/rust"]:
            source, target = f"/src/{part}", f"{RUST}/{part}"
            os.makedirs(os.path.dirname(target), exist_ok=True)
            subprocess.run(["cp", "-r", source, target], check=True)
        self.source, self.tests = open(RUST_EDIT).read(), open(RUST_TESTS).read()

    def cargo(self, *words):
        return ["cargo", *words, "--jobs", JOBS]

    def test(self, engines=ENGINES, filter=""):
        words = ["test", "-p", "tinystore", "--no-default-features", "--features", engines, "--lib"]
        return self.cargo(*words) + (["--", filter] if filter else [])

    def forget_everything(self):
        shutil.rmtree(f"{RUST}/target", ignore_errors=True)

    def forget_own_code(self):
        subprocess.run(["cargo", "clean", "-p", "tinystore"], cwd=RUST, check=True, capture_output=True)

    def edit(self):
        line = f"        std::hint::black_box({fresh()});\n"
        write(RUST_EDIT, self.source.replace(RUST_PLACE, RUST_PLACE + line, 1))

    def add_test(self):
        n = fresh()
        write(RUST_TESTS, self.tests + f"\n#[test]\nfn added_{n}() {{\n    assert_eq!({n}, {n});\n}}\n")

    def commands(self):
        release = self.cargo("build", "--release", "--manifest-path", "blood/bench/rust/Cargo.toml")
        return {
            "all": self.test(),
            "one": self.test("kv", "kv::"),
            "check": self.cargo("check", "-p", "tinystore", "--no-default-features", "--features", ENGINES),
            "release": release,
        }

    folder = RUST


class Blood:
    name = "blood"

    def prepare(self):
        subprocess.run(["sh", "/src/blood/tools/b", "all", "--version"], capture_output=True)
        self.source, self.tests = open(BLOOD_EDIT).read(), open(BLOOD_TESTS).read()

    def forget_everything(self):
        shutil.rmtree(f"{BLOOD}/.blood", ignore_errors=True)

    # Nothing but our own code is ever built: std comes compiled.
    forget_own_code = forget_everything

    def edit(self):
        line = f"    if target.path.len() == {fresh()}_000_000 {{ return false }}\n"
        write(BLOOD_EDIT, self.source.replace(BLOOD_PLACE, BLOOD_PLACE + line, 1))

    def add_test(self):
        n = fresh()
        write(BLOOD_TESTS, self.tests + f'\ntest "added {n}" {{ assert {n}u64 == {n} }}\n')

    def commands(self):
        return {
            "all": ["blood", "test", *ENGINES.split(",")],
            "one": ["blood", "test", "kv"],
            "check": ["blood", "check"],
            "release": ["blood", "build", "bench.main", "--release", "-o", "/work/builds/bench-blood"],
        }

    folder = BLOOD


def run(command, folder):
    """Seconds, the largest process in MiB, and what it printed."""
    began = time.monotonic()
    before = resource.getrusage(resource.RUSAGE_CHILDREN).ru_utime
    # `time -v` tells the largest process of this command alone.
    timed = ["/usr/bin/time", "-f", "largest %M", *command]
    done = subprocess.run(timed, cwd=folder, capture_output=True, text=True)
    seconds = time.monotonic() - began
    if done.returncode != 0:
        raise SystemExit(f"{' '.join(command)}\n{done.stdout[-2000:]}\n{done.stderr[-2000:]}")
    largest = int(re.findall(r"largest (\d+)", done.stderr)[-1]) / 1024
    cpu = resource.getrusage(resource.RUSAGE_CHILDREN).ru_utime - before
    result = {"seconds": seconds, "largest_mib": largest, "cpu_seconds": cpu}
    # Cargo says how long it built; the rest is the tests' own time.
    built = re.findall(r"Finished .* in (?:(\d+)m )?([\d.]+)s", done.stderr)
    if built:
        result["build_seconds"] = int(built[-1][0] or 0) * 60 + float(built[-1][1])
    return result


def steps(side, passes):
    """Name, how to get ready, which command, how many times."""
    warm = lambda: None
    return [
        ("tests from nothing", side.forget_everything, "all", 1),
        ("tests, dependencies ready", side.forget_own_code, "all", 2),
        ("nothing changed", warm, "all", passes),
        ("an edit, every test of four engines", side.edit, "all", passes),
        ("one engine, first time", warm, "one", 1),
        ("an edit, one engine's tests", side.edit, "one", passes),
        ("a new test, one engine's tests", side.add_test, "one", passes),
        ("check, first time", warm, "check", 1),
        ("an edit, check", side.edit, "check", passes),
        ("release program, first time", warm, "release", 1),
        ("an edit, release program", side.edit, "release", passes),
    ]


def main():
    options = argparse.ArgumentParser()
    options.add_argument("--passes", type=int, default=5)
    options.add_argument("--out", required=True)
    options.add_argument("--only", default="")
    options = options.parse_args()
    os.makedirs("/work/builds", exist_ok=True)
    os.makedirs(os.path.dirname(options.out), exist_ok=True)
    kept = {}
    for side in [Rust(), Blood()]:
        if options.only and side.name != options.only:
            continue
        side.prepare()
        for name, get_ready, command, times in steps(side, options.passes):
            results = []
            for _ in range(times):
                get_ready()
                results.append(run(side.commands()[command], side.folder))
            kept.setdefault(name, {})[side.name] = results
            seconds = [r["seconds"] for r in results]
            print(
                f"{side.name:6} {name:38} {statistics.median(seconds):8.2f} s"
                f"  ({min(seconds):.2f} to {max(seconds):.2f}),"
                f" largest process {max(r['largest_mib'] for r in results):.0f} MiB,"
                f" {statistics.median(r['cpu_seconds'] for r in results):.1f} s of processor"
                + (f", of them {statistics.median(r['build_seconds'] for r in results):.2f} s building" if "build_seconds" in results[0] else ""),
                flush=True,
            )
            with open(options.out, "w") as out:
                json.dump(kept, out, indent=1)


main()
