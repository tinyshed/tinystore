"""The application's own log lines: each printed as it is logged, and kept when the logger is a store's.

Written by tools/write_sync.py from logger.py: change that, and run it again.
"""

from __future__ import annotations

from typing import TYPE_CHECKING, Any

from ..logger import Levels, secrets
from ..logger import Logger as _Logger
from ..logger import LogHandler as _LogHandler
from ..logger import logger as _logger
from ._bridge import Handle, bare
from ._own import own

if TYPE_CHECKING:
    from collections.abc import Callable, Iterable
    from typing import TextIO

    from .._console import Console, ConsoleTime
    from ..logger import Level

__all__ = ["Levels", "LogHandler", "Logger", "logger", "secrets"]


class Logger(Handle, of=_Logger):
    """A logger of one stream, as ``store.logger`` and ``tinystore.logger`` make it.

    ``info``, ``warning`` and the rest return at once; a line goes to the
    console as it is logged, and when the logger is a store's becomes an
    event named log, its message the line's text, the call's fields its
    fields and bind's its context.
    """

    @property
    def stream(self) -> str:
        return self._it.stream

    @property
    def dropped(self) -> int:
        """The lines dropped since the logger began: a full buffer, or a write that failed."""
        return self._it.dropped

    def debug(self, message: str, /, **fields: Any) -> None:
        return self._it.debug(message, **fields)

    def info(self, message: str, /, **fields: Any) -> None:
        return self._it.info(message, **fields)

    def warning(self, message: str, /, **fields: Any) -> None:
        return self._it.warning(message, **fields)

    def error(self, message: str, /, **fields: Any) -> None:
        return self._it.error(message, **fields)

    def exception(self, message: str, /, **fields: Any) -> None:
        """An error, the exception being handled kept as its traceback under error."""
        return self._it.exception(message, **fields)

    def event(self, name: str, /, **fields: Any) -> None:
        """An event of the stream: named for itself, with no level and no message, written as a line is."""
        return self._it.event(name, **fields)

    def bind(self, **context: Any) -> Logger:
        """The logger of the same stream, buffer and console, its context these fields besides its own.

        A key it had already takes the new value where it stood, as a dict's
        update does, where it prints, in what is kept and for a query's where.
        """
        return self._bridge.wrap(self._it.bind(**context))

    def flush(self) -> None:
        """Hands what the buffer holds to the store now, as the timer does every second."""
        return self._bridge.wait(self._it.flush)

    def stop(self) -> None:
        """Hands over what the logger holds and stops its timer, as the store's close does."""
        return self._bridge.wait(self._it.stop)

    warn = warning


class LogHandler(_LogHandler):
    """A logging.Handler that logs into a logger: a record's extra its fields, its logger's name its context."""

    def __init__(self, into: Logger, level: int = 0) -> None:
        super().__init__(bare(into), level)
        self._sync = into

    @property
    def logger(self) -> Logger:  # pyright: ignore[reportIncompatibleMethodOverride]
        """The logger it logs into, whose flush hands its lines over now."""
        return self._sync


def logger(
    stream: str,
    *,
    level: Level | None = None,
    console: Console | None = None,
    time: ConsoleTime | None = None,
    hide_stream: bool = False,
    to: TextIO | None = None,
    redact: Iterable[str] = (),
    keep_url_passwords: bool = False,
    replace: Callable[[str, Any], Any] | None = None,
    source: bool = False,
    env: str | bool = True,
) -> Logger:
    """A logger of the console alone, for a program that wants the logger and no store::

        log = tinystore.logger("app", redact=tinystore.secrets)

    ``store.logger("app")`` in its place keeps every line too.
    """
    return own().wrap(
        _logger(
            stream,
            level=level,
            console=console,
            time=time,
            hide_stream=hide_stream,
            to=to,
            redact=redact,
            keep_url_passwords=keep_url_passwords,
            replace=replace,
            source=source,
            env=env,
        )
    )
