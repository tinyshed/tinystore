#!/usr/bin/env python3
"""Counts the lines of code of each part in both languages: lines.py

Empty lines and comments are left out, SQL inside the code counts. The Rust
holds more features than the port (see notes/gaps.md), so files that belong to
an unported feature are counted apart where a whole file or folder is one.
"""

import os
import re

HERE = os.path.dirname(os.path.abspath(__file__))
RUST = f"{HERE}/../../crates/tinystore/src"
BLOOD = f"{HERE}/.."

# Rust files of a part that hold only what the port leaves out.
UNPORTED = {
    "kv": ["locks/", "encrypted", "forward", "buffer", "fresh", "builds", "renewals", "batch"],
    "metrics": [
        "buckets", "budget", "compare", "describe", "explain", "exposition", "flush", "forward", "fuzzing", "grid", "held",
        "instruments", "listing", "own", "page", "prometheus", "rank", "recorder", "registry_", "remote", "replace",
        "spread", "system", "timer", "totals",
    ],
    "records": [
        "ahead", "buffer", "carried", "delete", "fuzzing", "level", "lines", "logfmt", "logger", "outbox", "poll",
        "sessions", "tail", "tx",
    ],
    "search": [
        "aliases", "awaited", "clusters", "forward", "held", "hybrid", "layouts", "legacy", "many", "matches", "open",
        "rabitq", "rebuild", "snippet", "synonyms", "table",
    ],
    "sqlite": [
        "capture", "constraint", "deferred", "division", "drafts", "given", "moment", "pages", "prefix", "settle", "vacuum",
    ],
    "compress": [],
}


def files(root, ending):
    for folder, folders, names in os.walk(root):
        folders[:] = [f for f in folders if not f.startswith(".") and f not in ("vendor", "exchange", "target")]
        for name in names:
            if name.endswith(ending):
                yield os.path.join(folder, name)


def is_test(path):
    return "_test" in path or "/tests/" in path or path.endswith("fixture.rs")


def count(path):
    """Lines of code, and lines of tests, which Rust also keeps inline."""
    text = open(path, encoding="utf-8").read()
    code, tests = text, ""
    if path.endswith(".rs"):
        text = re.sub(r"/\*.*?\*/", "", text, flags=re.S)
        at = re.search(r"^#\[cfg\(test\)\]\nmod \w+ \{", text, flags=re.M)
        code, tests = (text[: at.start()], text[at.start() :]) if at else (text, "")
    if is_test(path):
        code, tests = "", text
    real = lambda part: sum(1 for line in part.splitlines() if line.strip() and not line.strip().startswith("//"))
    return real(code), real(tests)


def main():
    rows = []
    for part in ["sqlite", "compress", "kv", "records", "metrics", "search"]:
        root = f"{RUST}/{part}"
        ported = [0, 0]
        apart = [0, 0]
        for path in files(root, ".rs"):
            name = os.path.relpath(path, root)
            target = apart if any(name.startswith(prefix) for prefix in UNPORTED[part]) else ported
            for i, lines in enumerate(count(path)):
                target[i] += lines
        blood = [0, 0]
        for path in files(f"{BLOOD}/{part}", ".blood"):
            for i, lines in enumerate(count(path)):
                blood[i] += lines
        rows.append((part, ported[0], apart[0], blood[0], ported[1], apart[1], blood[1]))
    rows.append(("all", *[sum(row[i] for row in rows) for i in range(1, 7)]))
    head = ("part", "rust code", "of unported files", "blood code", "rust tests", "of unported files", "blood tests")
    table = [head] + [tuple(str(cell) for cell in row) for row in rows]
    widths = [max(len(row[i]) for row in table) for i in range(len(head))]
    for number, row in enumerate(table):
        print("| " + " | ".join(cell.ljust(width) for cell, width in zip(row, widths)) + " |")
        if number == 0:
            print("|" + "|".join("-" * (width + 2) for width in widths) + "|")


main()
