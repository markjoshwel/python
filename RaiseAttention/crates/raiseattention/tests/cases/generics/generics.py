"""what a loop goes over, a with enters, or an Optional holds, as their annotations say"""

import sqlite3
from collections.abc import Iterator
from contextlib import contextmanager
from typing import Optional


@contextmanager
def connected(name: str) -> Iterator[sqlite3.Connection]:
    connection = sqlite3.connect(name)
    try:
        yield connection
    finally:
        connection.close()


def insert(name: str) -> None:
    with connected(name) as connection:
        connection.execute("insert into seen values (1)")


def commit_all(connections: list[sqlite3.Connection]) -> None:
    for connection in sorted(connections, key=id):
        connection.commit()
    for index, connection in enumerate(connections):
        print(index)
        connection.rollback()


def opened(names: tuple[str, ...]) -> list[sqlite3.Connection]:
    return [sqlite3.connect(name) for name in names]


def first(names: tuple[str, ...]) -> None:
    for connection in opened(names):
        connection.execute("select 1")


def maybe(connection: Optional[sqlite3.Connection]) -> None:
    if connection is not None:
        connection.commit()
