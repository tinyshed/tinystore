"""Forks and the copies kept from before a migration, through each way a store is reached."""

from __future__ import annotations

import pytest

import tinystore
from tinystore import ClosedError, ConflictError, InvalidError

ORDERS = "create table orders (id integer primary key, paid integer not null)"
MIGRATIONS = {"0001_orders.sql": ORDERS}


@pytest.fixture
async def app(store: tinystore.Store) -> tinystore.Database:
    app = await store.database("app", migrations=MIGRATIONS)
    await app.exec("insert into orders (paid) values (0), (1)")
    return app


async def _orders(db: tinystore.Database) -> int:
    return await db.scalar(int, "select count(*) from orders")


# contract: SQL-90, SQL-91
async def test_a_fork_is_its_own_database_until_it_is_dropped(store: tinystore.Store, app: tinystore.Database) -> None:
    trial = await app.fork("app-trial", ttl="2h")
    await trial.exec("delete from orders where paid = 0")
    await app.exec("insert into orders (paid) values (1)")
    assert (await _orders(app), await _orders(trial)) == (3, 1)
    with pytest.raises(ConflictError):
        await app.fork("app-trial")
    assert await _orders(await store.database("app-trial", backup=False, migrations=MIGRATIONS)) == 1

    await trial.drop()
    with pytest.raises(ClosedError):
        await _orders(trial)
    with pytest.raises(InvalidError):
        await app.drop()
    assert await _orders(app) == 3


# contract: SQL-92
async def test_a_forks_worker_takes_no_job_unless_the_fork_runs_them(app: tinystore.Database) -> None:
    await app.queue("mail", str).add("copied")
    ran: list[str] = []

    async def handle(job: str) -> None:
        ran.append(job)

    quiet = await app.fork("quiet")
    assert await quiet.queue("mail", str).run_due(handle) == 0
    running = await app.fork("running", run_jobs=True)
    assert await running.queue("mail", str).run_due(handle) == 1
    assert ran == ["copied"]
    await quiet.drop()
    await running.drop()


# contract: SQL-94, SQL-96
async def test_an_open_keeps_a_copy_and_an_additive_migration_is_no_wall(store: tinystore.Store) -> None:
    await store.database("shop", migrations=MIGRATIONS)
    week = {**MIGRATIONS, "0002_week.sql": "-- additive\nalter table orders add column week integer"}
    await store.database("shop", migrations=week, migration_copies=2)
    assert await _orders(await store.database("shop", migrations=MIGRATIONS)) == 0
    marked = {**week, "0003_drop.sql": "-- additive\ndrop table orders"}
    with pytest.raises(InvalidError, match="it drops the table orders"):
        await store.database("shop", migrations=marked)
    with pytest.raises(InvalidError, match="a count"):
        await store.database("shop", migration_copies=-1)
