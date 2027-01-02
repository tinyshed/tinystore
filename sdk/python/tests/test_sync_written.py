"""tinystore.sync holds the async module's every call: as its tool writes it now, and by each call's signature."""

from __future__ import annotations

import functools
import importlib
import importlib.util
import inspect
from pathlib import Path
from typing import TYPE_CHECKING, Any

import pytest

import tinystore
import tinystore.sync
from tinystore.sync._bridge import Handle

if TYPE_CHECKING:
    from types import ModuleType

ROOT = Path(__file__).parent.parent


def _tool() -> ModuleType:
    spec = importlib.util.spec_from_file_location("write_sync", ROOT / "tools" / "write_sync.py")
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    importlib.import_module("sys").modules["write_sync"] = module
    spec.loader.exec_module(module)
    return module


tool = _tool()


def test_the_sync_modules_are_what_the_async_ones_make_now() -> None:
    made: dict[str, str] = tool.formatted(tool.written())
    stale = [
        name
        for name, text in made.items()
        if (ROOT / "src" / "tinystore" / "sync" / name).read_text(encoding="utf-8") != text
    ]
    assert stale == [], "run: uv run --frozen python tools/write_sync.py"


def test_the_sync_package_exports_what_the_async_one_does() -> None:
    assert set(tinystore.sync.__all__) == {*tinystore.__all__, "TxBlock"}
    for name in tinystore.sync.__all__:
        assert getattr(tinystore.sync, name) is not None


def _awaits(call: object) -> bool:
    return inspect.iscoroutinefunction(call) or inspect.isasyncgenfunction(call)


def _handles() -> list[type]:
    """Every class the package exports that has a call to await."""
    found: list[type] = []
    for name in tinystore.__all__:
        made = getattr(tinystore, name)
        if not inspect.isclass(made) or made.__module__.startswith("typing"):
            continue
        public = [call for of in made.__mro__ for each, call in vars(of).items() if each[0] != "_"]
        if any(_awaits(call) for call in public):
            found.append(made)
    return found


def _parameters(call: Any) -> list[tuple[str, Any, Any]]:
    return [(each.name, each.kind, each.default) for each in inspect.signature(call).parameters.values()]


@pytest.mark.parametrize("of", _handles(), ids=lambda of: of.__name__)
def test_each_call_to_await_has_its_twin_with_the_same_parameters(of: type) -> None:
    twin = getattr(tinystore.sync, of.__name__)
    assert issubclass(twin, Handle)
    for name, call in inspect.getmembers(of, callable):
        if name.startswith("_"):
            continue
        mine = getattr(twin, name)
        assert not _awaits(mine), f"{of.__name__}.{name}"
        if (of.__name__, name) == ("Database", "tx"):
            # its function may be left out for a with block
            assert [each[0] for each in _parameters(mine)] == ["self", "fn"]
            continue
        assert _parameters(mine) == _parameters(call), f"{of.__name__}.{name}"


@pytest.mark.parametrize("name", ["open", "connect", "load_config", "logger"])
def test_the_packages_own_functions_take_the_same(name: str) -> None:
    mine, theirs = getattr(tinystore.sync, name), getattr(tinystore, name)
    assert _parameters(mine) == _parameters(theirs)
    assert not _awaits(mine)


def test_what_needs_no_loop_is_the_same_object() -> None:
    for name in ("sql", "trace", "Counter", "Fill", "InvalidError", "Quiet", "secrets"):
        assert getattr(tinystore.sync, name) is getattr(tinystore, name)
    assert functools.reduce(getattr, ("search", "or_"), tinystore.sync) is tinystore.search.or_
