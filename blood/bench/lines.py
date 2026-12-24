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

# Files that do the same on both sides, since they write and read the same
# bytes. Only these compare the languages and not the amount of features.
SAME = {
    "compress": ("bits checksum frame mod varint", "bits frame package pool rice varint"),
    "metrics": (
        "codec residuals values binary directory clock summary head exact ladder",
        "run run_times run_values xor floats deltas block_times block_values block_changes residuals clock directory "
        "head summary exact exact_words ladder sample",
    ),
    "records": (
        "block bloom ints stamp values segment head text",
        "columns/blob columns/bloom columns/calendar columns/ints columns/lent columns/stamp columns/stamped "
        "columns/strings columns/values rows/block_layout rows/block_narrow rows/block_read rows/block_values "
        "rows/block_write rows/checksum rows/head rows/presence rows/row rows/shared",
    ),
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
    code, tests = code_and_tests(path)
    return len(code), len(tests)


def code_and_tests(path):
    text = open(path, encoding="utf-8").read()
    code, tests = text, ""
    if path.endswith(".rs"):
        text = re.sub(r"/\*.*?\*/", "", text, flags=re.S)
        at = re.search(r"^#\[cfg\(test\)\]\nmod \w+ \{", text, flags=re.M)
        code, tests = (text[: at.start()], text[at.start() :]) if at else (text, "")
    if is_test(path):
        code, tests = "", text
    return real_lines(code), real_lines(tests)


def real_lines(text):
    lines = [line.strip() for line in text.splitlines()]
    return [line for line in lines if line and not line.startswith("//")]


def same_work():
    """Lines and characters of the files in SAME."""
    rows = [("formats", "rust lines", "blood lines", "rust characters", "blood characters")]
    for part, (rust, blood) in SAME.items():
        sizes = []
        for root, names, ending in [(f"{RUST}/{part}", rust, ".rs"), (f"{BLOOD}/{part}", blood, ".blood")]:
            lines = [line for name in names.split() for line in code_and_tests(f"{root}/{name}{ending}")[0]]
            sizes.append((len(lines), sum(map(len, lines))))
        (rust_lines, rust_chars), (blood_lines, blood_chars) = sizes
        rows.append((part, rust_lines, blood_lines, rust_chars, blood_chars))
    return rows


def show(rows):
    table = [tuple(str(cell) for cell in row) for row in rows]
    widths = [max(len(row[i]) for row in table) for i in range(len(table[0]))]
    for number, row in enumerate(table):
        print("| " + " | ".join(cell.ljust(width) for cell, width in zip(row, widths)) + " |")
        if number == 0:
            print("|" + "|".join("-" * (width + 2) for width in widths) + "|")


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
    show([head] + rows)
    print()
    show(same_work())


main()
