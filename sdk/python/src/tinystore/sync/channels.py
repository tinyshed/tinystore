"""Channels, as docs/guides/channels/README.md has them.

Written by tools/write_sync.py from channels.py: change that, and run it again.
"""

from __future__ import annotations

from typing import TYPE_CHECKING, Self

from ..channels import Channel as _Channel
from ..channels import Message, Missed, OnError, OnMissed
from ..channels import Subscription as _Subscription
from ..channels import TxChannel as _TxChannel
from ._bridge import Handle

if TYPE_CHECKING:
    from collections.abc import Callable, Iterator

    from .._wire.codec import Key

__all__ = ["Channel", "Message", "Missed", "OnError", "OnMissed", "Subscription", "TxChannel"]


class TxChannel[T](Handle, of=_TxChannel):
    """A channel's calls that a transaction takes too, from ``tx.with_(channel)``.

    There a message is handed over once the transaction commits.
    """

    @property
    def name(self) -> str:
        return self._it.name

    def under(self, *owners: Key) -> Self:
        """The branch of owners under this one: whose messages these are."""
        return self._bridge.wrap(self._it.under(*owners))

    def publish(self, value: T) -> None:
        """Hands value to every subscriber of this branch that listens now, and of those above it listened to recursive.

        It answers once the store has the message, not once anyone handled it.
        """
        return self._bridge.wait(self._it.publish, value)


class Channel[T](TxChannel[T], of=_Channel):
    """A channel of messages of one type, or one of its branches: ``store.channel(name, Chat)``."""

    def subscribers(self) -> int:
        """How many subscriptions a message published on this branch now would reach.

        This branch's own, and the recursive ones of it and of every branch
        above it, of every program that reaches the store. Without under it
        counts the root's, not every branch's.
        """
        return self._bridge.wait(self._it.subscribers)

    def subscribe(
        self,
        handler: Callable[[Message[T]], object],
        *,
        recursive: bool = False,
        on_missed: OnMissed | None = None,
        on_error: OnError | None = None,
    ) -> Subscription:
        """Calls handler with each message published from now on, one at a time and in order.

        It answers once the store has the subscription, so that a message
        published after it arrives. The handler runs in a thread of its own.
        What it raises
        goes to on_error, and the store's log says it once a minute without one::

            sub = chat.under(room_id).subscribe(lambda m: show(m.value), on_missed=lambda missed: reload())
            sub.stop()
        """
        return self._bridge.wrap(
            self._bridge.wait(
                self._it.subscribe,
                self._bridge.here(handler, "Channel.subscribe: its handler"),
                recursive=recursive,
                on_missed=self._bridge.here(on_missed, "Channel.subscribe: its on_missed"),
                on_error=self._bridge.here(on_error, "Channel.subscribe: its on_error"),
            )
        )

    def each(self, *, recursive: bool = False, on_missed: OnMissed | None = None) -> Iterator[Message[T]]:
        """The messages published from now on, as a loop: it listens from its first turn, and break ends it.

        A raise in the loop's body ends it too::

            for m in chat.under(room_id).each():
                save(m.value)
        """
        return self._bridge.walk(
            self._it.each(recursive=recursive, on_missed=self._bridge.here(on_missed, "Channel.each: its on_missed"))
        )


class Subscription(Handle, of=_Subscription):
    """A subscription whose handler is called with each message: stop ends it, and the store's close does."""

    def stop(self) -> None:
        """No call starts after it, and it answers once the running call ended; inside its own handler, at once."""
        return self._bridge.wait(self._it.stop)
