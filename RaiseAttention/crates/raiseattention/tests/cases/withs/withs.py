"""an ignore on a `with` line is for everything in its body"""

import sqlite3
from contextlib import contextmanager
from collections.abc import Iterator


@contextmanager
def connection() -> Iterator[sqlite3.Connection]:
    opened = sqlite3.connect("store.db")  # ra: ignore[sqlite3.Error] the caller's to mind
    try:
        yield opened
    finally:
        opened.close()


def covered() -> None:
    with connection() as store:  # ra: ignore[sqlite3.Error] an outage is the caller's to mind
        store.execute("insert into a values (1)")
        store.execute("insert into b values (2)")
        if store.in_transaction:
            store.commit()


def many_lines() -> None:
    with (
        connection() as store,
        open("log.txt") as log,  # ra: ignore[sqlite3.Error, OSError] on any line of the header
    ):
        store.execute(log.read())


def only_what_it_names() -> None:
    with connection() as store:  # ra: ignore[sqlite3.Error] not the open() below
        store.execute(open("query.sql").read())


def not_after_it() -> None:
    with connection() as store:  # ra: ignore[sqlite3.Error] the body, and no further
        store.execute("select 1")
    store.execute("select 2")


def stale() -> None:
    with connection() as store:  # ra: ignore[KeyError, sqlite3.Error] KeyError can't come of it
        store.execute("select 3")
