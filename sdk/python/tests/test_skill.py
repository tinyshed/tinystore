"""The skill the package carries for AI agents, ``.agents/skills/tinystore/SKILL.md``.

Its programs run, its calls are in ``skill_calls.py``, which pyright reads, and
it stays short, since a model reads all of it before it writes a line.
"""

from __future__ import annotations

import re
import subprocess
import sys
from pathlib import Path

import pytest

import tinystore
from ways import SERVED, until

SKILL = (Path(tinystore.__file__).parent / ".agents/skills/tinystore/SKILL.md").read_text(encoding="utf-8")
CALLS = (Path(__file__).parent / "skill_calls.py").read_text(encoding="utf-8")

PROSE = {
    "1.0",
    ".py",
    "sql.py",
    "jobs.py",
    "kv.py",
    "blobs.py",
    'python -c "import tinystore; print(tinystore.__path__[0])"',
    "tinystore.testing",
    "async for",
    "async with",
    "dict",
    "timedelta",
    '"0002_what_it_does.sql"',
    "in ?",
    "?",
    "pear",
    "pears",
    "from tinystore import sql",
    "tinystore status ./data",
    'tinystore sql ./data app "select …"',
    # of tinystore.sync, which the test below runs
    "import tinystore.sync as tinystore",
    "with db.tx() as tx:",
}
"""What the skill writes as code and no program does: files, commands and words of the language."""


def test_the_skill_is_at_most_1200_words() -> None:
    assert len(SKILL.split()) <= 1200


def test_every_call_the_skill_names_is_one_the_types_take() -> None:
    checked = _squeezed(CALLS)
    assert [span for span in _spans(SKILL) if span not in PROSE and _squeezed(span) not in checked] == []


@pytest.mark.skipif(not SERVED, reason="tinystore is not built here")
async def test_the_skills_program_runs_as_it_is_written(directory: Path) -> None:
    found = re.search(r"```python\n(.*?)```", SKILL, re.S)
    assert found is not None
    await _runs(found[1], directory)


@pytest.mark.skipif(not SERVED, reason="tinystore is not built here")
async def test_the_same_calls_run_without_asyncio(directory: Path) -> None:
    await _runs(
        """
import tinystore.sync as tinystore

with tinystore.open("data") as store:
    db = store.database("app", migrations={"0001_orders.sql": "create table orders (item text not null)"})
    with db.tx() as tx:
        tx.exec("insert into orders (item) values (?)", "book")
    print("sent", db.scalar(str, "select item from orders"))
""",
        directory,
    )


async def _runs(program: str, directory: Path) -> None:
    # its server leaves at once, so that the test's directory can go
    program = program.replace('open("data")', 'open("data", idle="1ms")')
    (directory / "program.py").write_text(program, encoding="utf-8")
    ran = subprocess.run([sys.executable, "program.py"], cwd=directory, capture_output=True, text=True, check=False)
    assert (ran.stdout, ran.stderr) == ("sent book\n", "")
    await until(lambda: not (directory / "data/server/SERVE").exists())


def _spans(markdown: str) -> list[str]:
    """The code between backticks outside the program, without what the table of mistakes calls wrong."""
    text = re.sub(r"\A---\n.*?\n---\n", "", markdown, flags=re.S)
    text = re.sub(r"^```.*?^```", "", text, flags=re.S | re.M)
    text = re.sub(r"^\|[^|]*\|", "|", text, flags=re.M)
    return [" ".join(span.split()) for span in re.findall(r"`([^`]+)`", text)]


def _squeezed(code: str) -> str:
    """Code as a formatter cannot change it: no space, and no comma before a bracket that closes."""
    return re.sub(r",([)\]}])", r"\1", re.sub(r"\s+", "", code))
