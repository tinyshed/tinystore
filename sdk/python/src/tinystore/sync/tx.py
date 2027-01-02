"""A transaction of the store's own files, which never holds the writer while the program awaits.

Written by tools/write_sync.py from tx.py: change that, and run it again.
"""

from __future__ import annotations

from typing import TYPE_CHECKING, Any, overload

from ..tx import Tx as _Tx
from ..tx import TxCounters as _TxCounters
from ._bridge import Handle, bare
from .kv import Branch

if TYPE_CHECKING:
    from .._wire.codec import Key
    from ..channels import Channel as _Channel
    from ..jobs import Queue as _Queue
    from ..kv import Bucket as _Bucket
    from ..kv import Counters as _Counters
    from .channels import Channel, TxChannel
    from .jobs import Queue, StoreTxQueue
    from .kv import Bucket, Counters, TxBucket

__all__ = ["Tx", "TxCounters"]


class Tx(Handle, of=_Tx):
    """The calls of a transaction, each through ``tx.with_(handle)``."""

    @overload
    def with_[T](self, handle: Bucket[T] | _Bucket[T]) -> TxBucket[T]: ...

    @overload
    def with_(self, handle: Counters | _Counters) -> TxCounters: ...

    @overload
    def with_[T](self, handle: Queue[T] | _Queue[T]) -> StoreTxQueue[T]: ...

    @overload
    def with_[T](self, handle: Channel[T] | _Channel[T]) -> TxChannel[T]: ...

    def with_(
        self,
        handle: Bucket[Any]
        | Counters
        | Queue[Any]
        | Channel[Any]
        | _Bucket[Any]
        | _Counters
        | _Queue[Any]
        | _Channel[Any],
    ) -> TxBucket[Any] | TxCounters | StoreTxQueue[Any] | TxChannel[Any]:
        """Takes a handle into the transaction: its calls then go through it."""
        return self._bridge.wrap(self._it.with_(bare(handle)))


class TxCounters(Branch, of=_TxCounters):
    """Counters inside a transaction: an add commits with its writes."""

    def add(self, key: Key, n: int = 1) -> None:
        """Adds n, 1 unless given, with the commit; the count is known once it has."""
        return self._bridge.wait(self._it.add, key, n)
