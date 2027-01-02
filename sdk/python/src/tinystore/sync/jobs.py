"""Work an application must do later, or now but outside the request that asked for it.

Written by tools/write_sync.py from jobs.py: change that, and run it again.
"""

from __future__ import annotations

from typing import TYPE_CHECKING, Any, Self, overload

from ..jobs import (
    Adding,
    AlertStatus,
    Backoff,
    Concurrency,
    Dedupe,
    Failed,
    Found,
    FoundDone,
    Gathered,
    Job,
    JobCounts,
    LastRun,
    Notice,
    Outcome,
    PastRun,
    Quiet,
    Source,
    WaitingError,
)
from ..jobs import Alert as _Alert
from ..jobs import Queue as _Queue
from ..jobs import Repeating as _Repeating
from ..jobs import Run as _Run
from ..jobs import Schedule as _Schedule
from ..jobs import StoreTxQueue as _StoreTxQueue
from ..jobs import TxQueue as _TxQueue
from ..jobs import Worker as _Worker
from ._bridge import Handle, plain

if TYPE_CHECKING:
    from collections.abc import Callable, Iterator
    from datetime import datetime
    from types import TracebackType
    from typing import Literal

    from .._page import Page
    from .._time import Duration
    from ..jobs import ListedState

__all__ = [
    "Adding",
    "Alert",
    "AlertStatus",
    "Backoff",
    "Concurrency",
    "Dedupe",
    "Failed",
    "Found",
    "FoundDone",
    "Gathered",
    "Job",
    "JobCounts",
    "LastRun",
    "Notice",
    "Outcome",
    "PastRun",
    "Queue",
    "Quiet",
    "Repeating",
    "Run",
    "Schedule",
    "Source",
    "StoreTxQueue",
    "TxQueue",
    "WaitingError",
    "Worker",
]


class Run(Handle, of=_Run):
    """This call on a job: what it is, its steps and progress, and the answers its handler returns.

    A cancel that takes the job while it runs, and its timeout, make ``stopped``
    True and the next call of the store CallCancelledError.
    """

    @property
    def id(self) -> str | None:
        """the job's id, None for one added without"""
        return self._it.id

    @property
    def at(self) -> datetime:
        """when the run was due, which "thirty days ago" counts from even when it starts late"""
        return self._it.at

    @property
    def attempt(self) -> int:
        """this run's number among the job's attempts, the first being 1"""
        return self._it.attempt

    @property
    def last_attempt(self) -> bool:
        """whether a run that fails now fails its job for good"""
        return self._it.last_attempt

    @property
    def group(self) -> str | None:
        return self._it.group

    @property
    def stopped(self) -> bool:
        """Whether the run passed its timeout or a cancel took its job: the handler should stop too."""
        return self._it.stopped

    def step[R](self, name: str, fn: Callable[[], R]) -> R:
        """Runs fn once in the job's run and keeps its answer, as JSON, across the job's attempts.

        The attempt after a retry, a lost worker or a restart gets the answer
        back without running fn again. A step whose attempt ends before its
        answer is kept runs again, so what fn does outside the store should
        bear doing twice. A name is the step's within its job, numbered in a
        loop: "model:1", "tool:1".
        """
        return self._bridge.wait(self._it.step, name, self._bridge.here(fn, "Run.step: its fn"))

    def set_progress(self, progress: Any) -> None:
        """Shows how far the job got, any JSON within 4 KiB: the latest goes, ten a second at most."""
        return self._bridge.run(self._it.set_progress, progress)

    @overload
    def wait_for[R](self, name: str, of: type[R], *, timeout: Duration | None = None) -> R | None: ...

    @overload
    def wait_for(self, name: str, of: None = None, *, timeout: Duration | None = None) -> Any: ...

    def wait_for(self, name: str, of: Any = None, *, timeout: Duration | None = None) -> Any:
        """The answer ``queue.answer`` gave the job under name, or None once timeout passed without one.

        While there is neither, the run ends here with a WaitingError, which
        ``except Exception`` lets through: nothing is held and no attempt
        counted, and the job starts again from its beginning when the answer
        comes or the wait is over, its steps kept. So what comes before the
        wait runs twice unless it is a step::

            decision = run.wait_for("approval", Decision, timeout="7d")
            if decision is None or not decision.approved:
                return  # refused, or nobody answered in a week

        The timeout counts from the first time the job came to this wait;
        without one it waits for as long as it takes. An answer that came
        before the wait is given at once.
        """
        return self._bridge.wait(self._it.wait_for, name, of, timeout=timeout)

    def done(self, result: Any = None) -> Outcome:
        """Ends the job done with what came of it, JSON within 1 MiB: return it.

        ``get``, a watch and a list of done jobs show it as the job's
        ``result``. A job with an id is kept with its result for an hour, or as
        long as the queue's keep_done or dedupe says. One without an id is gone
        at once.
        """
        return self._it.done(result)

    def retry(self, when: Duration | datetime | None = None) -> Outcome:
        """Runs the job again after its backoff, or at the time given, the run counted as an attempt: return it."""
        return self._it.retry(when)

    def snooze(self, when: Duration | datetime) -> Outcome:
        """Runs the job again at the time given, the run not counted: return it."""
        return self._it.snooze(when)

    def fail(self, reason: str | BaseException) -> Outcome:
        """Fails the job for good now, its reason kept as its error: return it."""
        return self._it.fail(reason)


class TxQueue[T](Handle, of=_TxQueue):
    """A queue's calls that a transaction of its database takes too, from ``tx.with_(queue)``.

    There a job it adds is there only if the transaction commits, and the
    queue's workers find it once it has, and ``get`` sees what the transaction
    wrote. A worker, a watch and a page work outside.
    """

    @property
    def name(self) -> str:
        return self._it.name

    def add(
        self,
        value: T,
        *,
        id: str | None = None,
        at: datetime | None = None,
        delay: Duration | None = None,
        group: str | None = None,
        every: Duration | None = None,
        cron: str | None = None,
        time_zone: str | None = None,
        dedupe: Duration | Dedupe | None = None,
        keep: Duration | None = None,
        ttl: Duration | None = None,
        expires_at: datetime | None = None,
        quiet: Quiet | Literal[False] | None = None,
    ) -> bool:
        """Adds a job unless its id is taken, and says whether it added one.

        An id is taken by a job scheduled, waiting or running, or done while
        the queue's dedupe keeps it; a job failed for good holds no id, and the
        new job takes its place. It returns once the job is on disk; a job
        without an id is always added.
        """
        return self._bridge.wait(
            self._it.add,
            value,
            id=id,
            at=at,
            delay=delay,
            group=group,
            every=every,
            cron=cron,
            time_zone=time_zone,
            dedupe=dedupe,
            keep=keep,
            ttl=ttl,
            expires_at=expires_at,
            quiet=quiet,
        )

    def set(
        self,
        id: str,
        value: T,
        *,
        at: datetime | None = None,
        delay: Duration | None = None,
        group: str | None = None,
        every: Duration | None = None,
        cron: str | None = None,
        time_zone: str | None = None,
        dedupe: Duration | Dedupe | None = None,
        keep: Duration | None = None,
        ttl: Duration | None = None,
        expires_at: datetime | None = None,
        quiet: Quiet | Literal[False] | None = None,
    ) -> None:
        """Makes the id's job this value at this time, whatever it was.

        One waiting is made new, a failed one starts again, and a running one
        runs once more after this run, with this value.
        """
        return self._bridge.wait(
            self._it.set,
            id,
            value,
            at=at,
            delay=delay,
            group=group,
            every=every,
            cron=cron,
            time_zone=time_zone,
            dedupe=dedupe,
            keep=keep,
            ttl=ttl,
            expires_at=expires_at,
            quiet=quiet,
        )

    def update(
        self,
        id: str,
        value: T,
        *,
        at: datetime | None = None,
        delay: Duration | None = None,
        group: str | None = None,
        every: Duration | None = None,
        cron: str | None = None,
        time_zone: str | None = None,
        dedupe: Duration | Dedupe | None = None,
        keep: Duration | None = None,
        ttl: Duration | None = None,
        expires_at: datetime | None = None,
        quiet: Quiet | Literal[False] | None = None,
    ) -> bool:
        """Changes the id's job when it is not running, its old value's steps dropped, and says whether it did."""
        return self._bridge.wait(
            self._it.update,
            id,
            value,
            at=at,
            delay=delay,
            group=group,
            every=every,
            cron=cron,
            time_zone=time_zone,
            dedupe=dedupe,
            keep=keep,
            ttl=ttl,
            expires_at=expires_at,
            quiet=quiet,
        )

    def upsert(
        self,
        id: str,
        value: T,
        *,
        at: datetime | None = None,
        delay: Duration | None = None,
        group: str | None = None,
        every: Duration | None = None,
        cron: str | None = None,
        time_zone: str | None = None,
        dedupe: Duration | Dedupe | None = None,
        keep: Duration | None = None,
        ttl: Duration | None = None,
        expires_at: datetime | None = None,
        quiet: Quiet | Literal[False] | None = None,
    ) -> bool:
        """Adds the job under id when it is free, or brings the one there to this call.

        Its value, group, repeat and options of its own are written where they
        differ, its time, attempts and steps kept. A changed value drops the
        steps kept for the old one; a changed repeat moves a job not yet due to
        the repeat's next time. It says whether it added or changed anything:
        a job that already was so is not written, so it is cheap to call on
        every request. ``at`` and ``delay`` count only when it adds.

            changed = polls.upsert(f"group:{g}", Poll(group=g), every="3m")
        """
        return self._bridge.wait(
            self._it.upsert,
            id,
            value,
            at=at,
            delay=delay,
            group=group,
            every=every,
            cron=cron,
            time_zone=time_zone,
            dedupe=dedupe,
            keep=keep,
            ttl=ttl,
            expires_at=expires_at,
            quiet=quiet,
        )

    def gather(
        self,
        id: str,
        items: T,
        *,
        settle: Duration,
        max: Duration | None = None,
        group: str | None = None,
        dedupe: Duration | Dedupe | None = None,
        keep: Duration | None = None,
        ttl: Duration | None = None,
        expires_at: datetime | None = None,
        quiet: Quiet | Literal[False] | None = None,
    ) -> Gathered:
        """Gathers items, a list, into the job under id, which runs settle after the last gather.

        A job scheduled or waiting takes them after its own, in the order they
        came, and is due settle after this gather, never later than max after
        the gather that started it. With no job there it adds one of these
        items; a running one runs on with what it read, and its next run takes
        only what is gathered meanwhile, at its settle time, once it ends well; a
        retry takes both, and a failure for good leaves the gathered ones a job of
        their own. A done job its dedupe holds keeps the id, count 0; a failed one
        gives it up, as to
        add. A value that is no list, there or here, or a job that repeats, is
        InvalidError::

            batch = store.queue("notify-batch", list[Notice])
            gathered = batch.gather("grades:7", [Notice(course=1)], settle="5m", max="1h")
        """
        return self._bridge.wait(
            self._it.gather,
            id,
            items,
            settle=settle,
            max=max,
            group=group,
            dedupe=dedupe,
            keep=keep,
            ttl=ttl,
            expires_at=expires_at,
            quiet=quiet,
        )

    def cancel(self, id: Job[T] | str) -> bool:
        """Takes a job, whatever its state, and says whether it was there.

        It takes the job under an id, or a job a list gave: by its id, or for
        one without, by the row it was listed from. A job retried, run again
        for its repeat or cancelled since is in no row, and its cancel takes
        nothing, never another job. A running one's handler is told to stop,
        and what it returns then settles nothing; a repeating one stops::

            for job in emails.all(state="scheduled"):
                if job.value.to == bounced:
                    emails.cancel(job)
        """
        return self._bridge.wait(self._it.cancel, id)

    def answer(self, id: str, name: str, answer: Any) -> bool:
        """Gives the job under id the answer name, any JSON, which its run waits for with ``run.wait_for``.

        A job that waits for it starts again at once, and one that has not come
        to its wait yet finds it there. The first answer counts: it says
        whether this one did, and not one before it or the end of the wait. A
        job that is gone, done or failed, is NotFoundError::

            refunds.answer("refund:41", "approval", Decision(approved=True))
        """
        return self._bridge.wait(self._it.answer, id, name, answer)

    def settle(self, id: str, found: FoundDone | Literal["not-done"]) -> bool:
        """Settles the job under id whose state is unknown, as somebody who looked says, and says whether it did.

        ``{"done": 42}`` is done with this result; "not-done" runs the job
        again, or fails it for good with no attempt left. It is False for a job
        that is not unknown, one settled meanwhile among them.
        """
        return self._bridge.wait(self._it.settle, id, found)

    def get(self, id: str) -> Job[T] | None:
        """Where the job under id is; None for an id with no job."""
        return self._bridge.wait(self._it.get, id)


class Queue[T](TxQueue[T], of=_Queue):
    """A queue of jobs of one type, run in the order of their time: open it with ``store.queue(name, type)``."""

    def adding(
        self,
        value: T,
        *,
        id: str | None = None,
        at: datetime | None = None,
        delay: Duration | None = None,
        group: str | None = None,
        every: Duration | None = None,
        cron: str | None = None,
        time_zone: str | None = None,
        dedupe: Duration | Dedupe | None = None,
        keep: Duration | None = None,
        ttl: Duration | None = None,
        expires_at: datetime | None = None,
        quiet: Quiet | Literal[False] | None = None,
    ) -> Adding:
        """A job's add for a batch of the database the queue was opened from.

        ``db.batch`` writes it with the batch's statements, so the job commits
        with the rows or not at all, and shares the commit with every other
        write of the file, where ``db.tx`` holds the writer and pays a sync of
        its own. It adds as ``add`` does, unless its id is taken: its ``Done``
        in the batch's answer changed 1 job, or 0.

            db.batch([sql("update notes set body = ? where id = ?", body, id), indexing.adding(Index(id))])
        """
        return self._it.adding(
            value,
            id=id,
            at=at,
            delay=delay,
            group=group,
            every=every,
            cron=cron,
            time_zone=time_zone,
            dedupe=dedupe,
            keep=keep,
            ttl=ttl,
            expires_at=expires_at,
            quiet=quiet,
        )

    def runs(self, *, id: str | None = None, limit: int | None = None, after: str | None = None) -> Page[PastRun]:
        """The runs the queue's jobs made, or those of the job under id alone, the last started first.

        When each started and ended, how, and why it failed, one whose process
        died among them. A queue opened without ``keep_runs`` keeps none.
        """
        return self._bridge.wait(self._it.runs, id=id, limit=limit, after=after)

    def counts(self) -> JobCounts:
        """How many jobs the queue holds in each state, from one snapshot; it reads no value."""
        return self._bridge.wait(self._it.counts)

    def watch(self, id: str) -> Iterator[Job[T]]:
        """The job under id as it is, then again each time it changes; it ends with the job.

        Done, failed, or cancelled, a state only a watcher sees, end it. An id
        with no job yields nothing. A watch whose connection is lost watches
        again on the next; a job that ended meanwhile ends it without its last
        state.
        """
        return self._bridge.walk(self._it.watch(id))

    def list(
        self,
        *,
        prefix: str | None = None,
        state: ListedState | None = None,
        after: str | None = None,
        limit: int | None = None,
    ) -> Page[Job[T]]:
        """A page of the queue's jobs: with no prefix every job, those with ids by id,
        then those without as they run, then those without that failed.
        """
        return self._bridge.wait(self._it.list, prefix=prefix, state=state, after=after, limit=limit)

    def all(
        self, *, prefix: str | None = None, state: ListedState | None = None, limit: int | None = None
    ) -> Iterator[Job[T]]:
        """Every job the options name, a page at a time, holding nothing between pages.

        A job whose value no longer reads is a CorruptError in its place,
        naming it, and iterating the same walk again goes on past it.
        """
        return self._bridge.walk(self._it.all(prefix=prefix, state=state, limit=limit), ahead=True)

    @overload
    def work(
        self,
        handler: Callable[[T, Run], Outcome | None],
        *,
        concurrency: int | None = None,
        check: Callable[[T, Run], Found] | Callable[[T], Found] | Literal["unknown"] | None = None,
    ) -> Worker: ...

    @overload
    def work(
        self,
        handler: Callable[[T], Outcome | None],
        *,
        concurrency: int | None = None,
        check: Callable[[T, Run], Found] | Callable[[T], Found] | Literal["unknown"] | None = None,
    ) -> Worker: ...

    def work(
        self,
        handler: Callable[..., Any],
        *,
        concurrency: int | None = None,
        check: Callable[..., Any] | Literal["unknown"] | None = None,
    ) -> Worker:
        """Runs handler on each job as it falls due, and returns the running worker at once.

        Each run has a thread of its own. Nothing stops a thread,
        so a long one looks at ``run.stopped``: past its timeout, or
        once a cancel took its job, the next call of the store it makes is
        CallCancelledError, and ten seconds later the worker waits for it no
        more::

            def refresh(account: int, run: tinystore.Run) -> None:
                profile = run.step("fetch", lambda: requests.get(url_of(account)).json())
                Account.objects.filter(id=account).update(profile=profile)

            syncs.work(refresh, concurrency=4)

        A handler that has no use for its run leaves the parameter out, and so
        may a check: ``def refresh(account: int) -> None``. A second parameter
        with a default, as in ``lambda account, url=url: ...``, keeps its
        default, unless its name is ``run``.

        As many run at once as the queue's concurrency lets, one when it sets
        none, or concurrency under it. Stop it at shutdown, as store.close()
        does. A worker whose connection is lost reaches the store again, the
        jobs it held running again as a dead worker's would.

        For work a second call would do twice, a payment or a message, give it
        a ``check``, which gets what the handler gets: it is asked before a job
        whose last run ended without an answer, by an error or a process that
        died, runs again, and past its last attempt too. "unknown" in its
        place, for a remote that cannot be asked, leaves such a job unknown
        until ``settle``. Give every worker of the queue the same::

            def check(course: Course, run: tinystore.Run) -> tinystore.Found:
                found = remote.find(course.name)
                return {"done": found.id} if found else "not-done"

            courses.work(create, check=check)
        """
        return self._bridge.wrap(
            self._bridge.run(
                self._it.work,
                plain(handler, "Queue.work: its handler"),
                concurrency=concurrency,
                check=plain(check, "Queue.work: its check"),
            )
        )

    @overload
    def run_due(
        self,
        handler: Callable[[T, Run], Outcome | None],
        *,
        concurrency: int | None = None,
        check: Callable[[T, Run], Found] | Callable[[T], Found] | Literal["unknown"] | None = None,
    ) -> int: ...

    @overload
    def run_due(
        self,
        handler: Callable[[T], Outcome | None],
        *,
        concurrency: int | None = None,
        check: Callable[[T, Run], Found] | Callable[[T], Found] | Literal["unknown"] | None = None,
    ) -> int: ...

    def run_due(
        self,
        handler: Callable[..., Any],
        *,
        concurrency: int | None = None,
        check: Callable[..., Any] | Literal["unknown"] | None = None,
    ) -> int:
        """Runs what is due when it starts and what falls due meanwhile, then says how many jobs ran.

        It never waits for a later job. Tests, scripts and commands use it. Each run has a thread of its own.
        """
        return self._bridge.wait(
            self._it.run_due,
            plain(handler, "Queue.run_due: its handler"),
            concurrency=concurrency,
            check=plain(check, "Queue.run_due: its check"),
        )


class StoreTxQueue[T](Handle, of=_StoreTxQueue):
    """A queue's writes inside the store's transaction, from ``tx.with_(queue)`` in ``store.tx``.

    Each is kept for the commit, which makes them all or none, so what one
    did is known once the transaction has committed.
    """

    @property
    def name(self) -> str:
        return self._it.name

    def add(
        self,
        value: T,
        *,
        id: str | None = None,
        at: datetime | None = None,
        delay: Duration | None = None,
        group: str | None = None,
        every: Duration | None = None,
        cron: str | None = None,
        time_zone: str | None = None,
        dedupe: Duration | Dedupe | None = None,
        keep: Duration | None = None,
        ttl: Duration | None = None,
        expires_at: datetime | None = None,
        quiet: Quiet | Literal[False] | None = None,
    ) -> None:
        """Adds a job unless its id is taken, with the commit."""
        return self._bridge.wait(
            self._it.add,
            value,
            id=id,
            at=at,
            delay=delay,
            group=group,
            every=every,
            cron=cron,
            time_zone=time_zone,
            dedupe=dedupe,
            keep=keep,
            ttl=ttl,
            expires_at=expires_at,
            quiet=quiet,
        )

    def set(
        self,
        id: str,
        value: T,
        *,
        at: datetime | None = None,
        delay: Duration | None = None,
        group: str | None = None,
        every: Duration | None = None,
        cron: str | None = None,
        time_zone: str | None = None,
        dedupe: Duration | Dedupe | None = None,
        keep: Duration | None = None,
        ttl: Duration | None = None,
        expires_at: datetime | None = None,
        quiet: Quiet | Literal[False] | None = None,
    ) -> None:
        """Makes the id's job this value at this time, whatever it was, with the commit."""
        return self._bridge.wait(
            self._it.set,
            id,
            value,
            at=at,
            delay=delay,
            group=group,
            every=every,
            cron=cron,
            time_zone=time_zone,
            dedupe=dedupe,
            keep=keep,
            ttl=ttl,
            expires_at=expires_at,
            quiet=quiet,
        )

    def update(
        self,
        id: str,
        value: T,
        *,
        at: datetime | None = None,
        delay: Duration | None = None,
        group: str | None = None,
        every: Duration | None = None,
        cron: str | None = None,
        time_zone: str | None = None,
        dedupe: Duration | Dedupe | None = None,
        keep: Duration | None = None,
        ttl: Duration | None = None,
        expires_at: datetime | None = None,
        quiet: Quiet | Literal[False] | None = None,
    ) -> None:
        """Changes the id's job when it is not running, its old value's steps dropped, with the commit."""
        return self._bridge.wait(
            self._it.update,
            id,
            value,
            at=at,
            delay=delay,
            group=group,
            every=every,
            cron=cron,
            time_zone=time_zone,
            dedupe=dedupe,
            keep=keep,
            ttl=ttl,
            expires_at=expires_at,
            quiet=quiet,
        )

    def upsert(
        self,
        id: str,
        value: T,
        *,
        at: datetime | None = None,
        delay: Duration | None = None,
        group: str | None = None,
        every: Duration | None = None,
        cron: str | None = None,
        time_zone: str | None = None,
        dedupe: Duration | Dedupe | None = None,
        keep: Duration | None = None,
        ttl: Duration | None = None,
        expires_at: datetime | None = None,
        quiet: Quiet | Literal[False] | None = None,
    ) -> None:
        """Adds the job under id, or brings the one there to this call, its time kept, with the commit."""
        return self._bridge.wait(
            self._it.upsert,
            id,
            value,
            at=at,
            delay=delay,
            group=group,
            every=every,
            cron=cron,
            time_zone=time_zone,
            dedupe=dedupe,
            keep=keep,
            ttl=ttl,
            expires_at=expires_at,
            quiet=quiet,
        )

    def cancel(self, id: Job[T] | str) -> None:
        """Takes the job under id, or a job a list gave, whatever its state, with the commit."""
        return self._bridge.wait(self._it.cancel, id)


class Repeating(Handle, of=_Repeating):
    """What a schedule and an alert both are: a job that repeats under its name, and the worker that runs it."""

    @property
    def name(self) -> str:
        return self._it.name

    def run_due(self) -> int:
        """Runs the job when it is due, as a queue's run_due does; an alert's job is its check."""
        return self._bridge.wait(self._it.run_due)

    def run_now(self) -> None:
        """Runs the job once as soon as a worker is free, its later times as they were.

        Run at 03:29, a schedule of 03:30 runs again at 03:30. A run under way
        is followed by one more right after it, never beside it. One whose job
        a cancel took is ``NotFoundError`` until the program opens it again.
        """
        return self._bridge.wait(self._it.run_now)

    def stop(self) -> None:
        """Stops the worker, as a worker's stop does; where an alert stands is kept."""
        return self._bridge.wait(self._it.stop)

    def cancel(self) -> bool:
        """Removes the job until the program opens it again, and says whether it was there.

        An alert forgets where it stood, and one that fires says nothing more.
        """
        return self._bridge.wait(self._it.cancel)


class Schedule(Repeating, of=_Schedule):
    """A repeat the code owns: one repeating job under its name, and the worker that runs it."""

    def get(self) -> Job[None] | None:
        """When it runs next, how its last run went, and in last_success when one last went well."""
        return self._bridge.wait(self._it.get)

    def runs(self, *, limit: int | None = None, after: str | None = None) -> Page[PastRun]:
        """The schedule's runs, the last started first, one whose process died among them.

        A schedule opened without ``keep_runs`` keeps none.
        """
        return self._bridge.wait(self._it.runs, limit=limit, after=after)


class Alert(Repeating, of=_Alert):
    """A condition the program checks on a repeat, and the worker that checks it."""

    def get(self) -> AlertStatus | None:
        """Where the alert stands; None once a cancel took it."""
        return self._bridge.wait(self._it.get)


class Worker(Handle, of=_Worker):
    """A worker running a queue's handlers here while the store's loop claims their jobs."""

    def stop(self) -> None:
        """Takes no job more and waits for the handlers under way, each bounded by its timeout.

        The store gives back the jobs it held for them, and ends the worker
        once their answers are written.
        """
        return self._bridge.wait(self._it.stop)

    def __enter__(self) -> Self:
        self._bridge.wait(self._it.__aenter__)
        return self

    def __exit__(
        self, kind: type[BaseException] | None, error: BaseException | None, trace: TracebackType | None
    ) -> None:
        self._bridge.wait_for(lambda: self._it.__aexit__(kind, error, trace), stoppable=False)
