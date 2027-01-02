"""The names that left the public surface, each answering with what to write now.

``bounds.QUERY_SERIES``, which 0.14.0 removed, would be Python's own "has no
attribute". ``protocol/gone.catalogue`` holds every such name, and the module
or the class that had it gets a ``__getattr__`` here, which Python asks only
for a name it did not find. A type checker knows nothing of it, and still
refuses the name.
"""

from __future__ import annotations

import inspect
import sys
from typing import TYPE_CHECKING, Any, cast

from ._wire.gone import Gone, gone
from .errors import InvalidError

if TYPE_CHECKING:
    from collections.abc import Callable, Mapping
    from types import ModuleType

    from .errors import What


_PACKAGE = "tinystore"
"""The catalogue's owner of the names the package itself had."""


class GoneNameError(InvalidError, AttributeError):
    """A name that left: an AttributeError too, so that ``hasattr`` and a ``getattr`` with a default answer as ever.

    Python puts its own "cannot import name" in its place at a ``from … import``.
    """

    def __init__(self, message: str, what: What | None = None, fix: str | None = None) -> None:
        super().__init__(message, {"reason": "name/gone"} if what is None else what)
        if fix is not None:
            self.fix = fix
            self._say_the_way_on()


def answer_gone(package: Mapping[str, Any]) -> None:
    """Has each module and class of ``package`` that lost a name answer for it, by the catalogue."""
    for owner, names in gone.items():
        holder = _holder(package, owner)
        if inspect.ismodule(holder):
            vars(holder)["__getattr__"] = _of_module(holder, owner, names)
        elif inspect.isclass(holder) and "__getattr__" not in vars(holder):
            # a class that has one of its own asks the catalogue itself, as a page does
            cast("Any", holder).__getattr__ = _of_class(holder, owner, names)


def missing(of: object, owner: str, name: str) -> AttributeError:
    """What a name that ``of`` does not have raises: the way on when ``owner`` had it once, or Python's own words."""
    left = gone.get(owner, {}).get(name)
    if left is not None:
        return GoneNameError(_said(owner, name, left), fix=left.fix)
    return AttributeError(f"{type(of).__name__!r} object has no attribute {name!r}", name=name, obj=of)


def _holder(package: Mapping[str, Any], owner: str) -> object:
    """The package, what it exports under a name, or what a module of it has there, as ``metrics.SeriesPage``."""
    if owner == _PACKAGE:
        return sys.modules.get(package.get("__name__", ""))
    if owner in package:
        return package[owner]
    modules = [vars(each) for each in package.values() if inspect.ismodule(each)]
    return next((names[owner] for names in modules if owner in names), None)


def _of_module(module: ModuleType, owner: str, names: Mapping[str, Gone]) -> Callable[[str], Any]:
    def answer(name: str) -> Any:
        left = names.get(name)
        if left is None:
            raise AttributeError(f"module {module.__name__!r} has no attribute {name!r}", name=name, obj=module)
        raise GoneNameError(_said(owner, name, left), fix=left.fix)

    return answer


def _of_class(cls: type, owner: str, names: Mapping[str, Gone]) -> Callable[[Any, str], Any]:
    # it reads nothing of the object, which copy and pickle ask before it is filled
    before = cast("Callable[[Any, str], Any] | None", getattr(cls, "__getattr__", None))

    def answer(self: Any, name: str) -> Any:
        if name not in names and before is not None:
            return before(self, name)
        raise missing(self, owner, name)

    return answer


def _said(owner: str, name: str, left: Gone) -> str:
    return f"{owner}.{name} is gone since {left.since}"
