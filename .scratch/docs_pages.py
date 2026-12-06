"""Moves the guides' TypeScript and Python reads and aggregates to the page they answer."""

import re
import sys


def closing(text: str, start: int) -> int:
    """The index just past the parenthesis that closes the one at `start`."""
    depth = 0
    for at in range(start, len(text)):
        if text[at] == "(":
            depth += 1
        elif text[at] == ")":
            depth -= 1
            if depth == 0:
                return at + 1
    raise ValueError("unclosed call")


def python(text: str, call: str, field: str) -> str:
    pattern = re.compile(r"^(\s*)(\w+) = await (store\.metrics\." + call + r")\(", re.M)
    out, at = [], 0
    for match in pattern.finditer(text):
        end = closing(text, match.end() - 1)
        out.append(text[at : match.start()])
        out.append(f"{match.group(1)}{match.group(2)} = (await {match.group(3)}{text[match.end() - 1 : end]}).{field}")
        at = end
    out.append(text[at:])
    return "".join(out)


def typescript(text: str, call: str, field: str) -> str:
    def named(match: re.Match[str]) -> str:
        name = match.group(2)
        binding = field if name == field else f"{field}: {name}"
        return f"{match.group(1)}const {{ {binding} }} = await store.metrics.{call}("

    return re.sub(r"^(\s*)const (\w+) = await store\.metrics\." + call + r"\(", named, text, flags=re.M)


for path in sys.argv[1:]:
    text = open(path, encoding="utf-8").read()
    for call, field in (("read", "series"), ("aggregate", "groups")):
        text = typescript(text, call, field)
        text = python(text, call, field)
    open(path, "w", encoding="utf-8", newline="\n").write(text)
