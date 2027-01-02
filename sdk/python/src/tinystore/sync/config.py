"""A program's settings as one typed value, as docs/guides/config/README.md has it.

Written by tools/write_sync.py from config.py: change that, and run it again.
"""

from __future__ import annotations

from typing import TYPE_CHECKING, Any, Self

from ..config import Config as _Config
from ..config import (
    Entries,
    EnvLayer,
    Explained,
    FileLayer,
    Given,
    Items,
    Line,
    LoadedConfig,
    Origin,
    Range,
    Secret,
    chosen_by,
    entries,
    env,
    file,
    live,
    secret,
)
from ._bridge import Handle

if TYPE_CHECKING:
    from collections.abc import Callable, Iterator, Mapping
    from types import TracebackType

__all__ = [
    "Config",
    "Entries",
    "EnvLayer",
    "Explained",
    "FileLayer",
    "Given",
    "Items",
    "Line",
    "LoadedConfig",
    "Origin",
    "Range",
    "Secret",
    "chosen_by",
    "entries",
    "env",
    "file",
    "live",
    "secret",
]


class Config[T](Handle, of=_Config):
    """A program's settings as one typed value, read from memory: ``store.config(name, [Settings, …])``."""

    @property
    def name(self) -> str:
        return self._it.name

    @property
    def value(self) -> T:
        """The settings as they are now: a read of memory, so read it where it is used."""
        return self._it.value

    @property
    def version(self) -> int:
        """The version of the changes the value holds, which if_version takes."""
        return self._it.version

    def update(self, changes: Mapping[str, Any], *, if_version: int | None = None) -> None:
        """Changes live settings: kept in the store, over every layer until reset, seen by every handle.

        The value they make passes validate first; all are kept or none. When
        another change came first it waits a moment and is made on the newer
        settings; it is ConflictError only once others came first for 30
        seconds. With ``if_version``, one another change came before is
        ConflictError at once.
        """
        return self._bridge.wait(self._it.update, changes, if_version=if_version)

    def reset(self, path: str = "") -> None:
        """Drops the change kept of the setting or the group at path, or of every setting."""
        return self._bridge.wait(self._it.reset, path)

    def watch(self) -> Iterator[T]:
        """The settings now, then after every change made in this process or another; one behind gets the newest.

        It ends when the store closes.
        """
        return self._bridge.walk(self._it.watch())

    def explain(self) -> Explained:
        """Every setting with its value, the layer that gave it and what it went over; notes, what was not used."""
        return self._it.explain()

    def on_change(self, watcher: Callable[[T], None]) -> None:
        """Calls watcher, a plain function, with the settings now and after every change.

        It is for what follows a config inside the SDK, and an async one is InvalidError.
        """
        relay = self._bridge.relay(watcher, "Config.on_change: its watcher")

        async def watched() -> None:
            self._it.on_change(relay)
            await relay.first()

        self._bridge.wait(watched)

    def stop(self) -> None:
        """Stops following the config: the store closes."""
        return self._bridge.wait(self._it.stop)

    def __enter__(self) -> Self:
        self._bridge.wait(self._it.__aenter__)
        return self

    def __exit__(
        self, kind: type[BaseException] | None, error: BaseException | None, trace: TracebackType | None
    ) -> None:
        self._bridge.wait_for(lambda: self._it.__aexit__(kind, error, trace), stoppable=False)
