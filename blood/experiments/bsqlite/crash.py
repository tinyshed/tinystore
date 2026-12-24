#!/usr/bin/env python3
"""Kills the writing program again and again, and looks at what is left.

    crash.py <trial> [rounds] [callers] [full|os]

After every kill the real sqlite3 checks a copy of the file: it must be whole,
and every number the program had called saved must be in it. The next round goes
on with the same file, so bsqlite also has to recover its own leftovers.

A killed program is not a power loss: what it wrote is still in the system's
memory. For that, count the waits for the disk instead (see the README).
"""

import os
import random
import shutil
import signal
import subprocess
import sys
import tempfile
import time

trial = sys.argv[1]
rounds = int(sys.argv[2]) if len(sys.argv) > 2 else 20
callers = sys.argv[3] if len(sys.argv) > 3 else "8"
durability = sys.argv[4] if len(sys.argv) > 4 else "full"

random.seed(1)
folder = tempfile.mkdtemp(prefix="crash", dir="/work")
path = os.path.join(folder, "a.db")
saved = set()
bad = 0
for turn in range(rounds):
    program = subprocess.Popen([trial, path, durability, callers, "60"], stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    time.sleep(0.05 + random.random() * 0.4)
    program.send_signal(signal.SIGKILL)
    said, errors = program.communicate()
    # The last line may be cut in the middle.
    saved.update(int(line) for line in said.decode().split("\n")[:-1] if line)

    copy = os.path.join(folder, "copy")
    shutil.rmtree(copy, ignore_errors=True)
    os.mkdir(copy)
    for name in os.listdir(folder):
        # Without the -shm, so that the real one reads the WAL from its start.
        if name.startswith("a.db") and not name.endswith("-shm"):
            shutil.copy(os.path.join(folder, name), copy)
    ask = lambda sql: subprocess.run(["sqlite3", os.path.join(copy, "a.db"), sql], capture_output=True, text=True)
    whole = ask("pragma integrity_check")
    listed = ask("select v from t") if saved else None
    there = {int(line) for line in listed.stdout.split()} if listed else set()
    lost = saved - there
    if whole.stdout.strip() != "ok" or lost or errors:
        bad += 1
        print(f"round {turn}: {whole.stdout.strip()[:200]} {whole.stderr.strip()[:200]} lost {len(lost)} {errors.decode()[:300]}")
print(f"{rounds} kills, {len(saved)} numbers saved, {callers} callers, {durability}: {bad} bad rounds")
shutil.rmtree(folder)
