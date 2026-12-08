"""a try round a @contextmanager function's yield is round the with body too"""

import sqlite3
from collections.abc import Generator
from contextlib import contextmanager, suppress


class StoreUnavailable(Exception):
    pass


@contextmanager
def connection() -> Generator[sqlite3.Connection]:
    conn = sqlite3.connect("x.db")
    try:
        yield conn
    except sqlite3.OperationalError as error:
        raise StoreUnavailable("locked") from error
    finally:
        conn.close()


@contextmanager
def quiet() -> Generator[sqlite3.Connection]:
    conn = sqlite3.connect("x.db")
    with suppress(sqlite3.Error):
        yield conn


@contextmanager
def loose() -> Generator[sqlite3.Connection]:
    """the try is over before the yield, so it's round nothing"""

    try:
        conn = sqlite3.connect("x.db")
    except sqlite3.Error:
        raise StoreUnavailable("gone") from None
    yield conn


class Store:
    @contextmanager
    def _connection(self) -> Generator[sqlite3.Connection]:
        conn = sqlite3.connect("x.db")
        try:
            yield conn
        except Exception as error:
            raise StoreUnavailable("anything") from error

    def read(self) -> None:
        """everything in the block comes out as StoreUnavailable"""

        with self._connection() as conn:
            conn.execute("select 1")


def read() -> None:
    """OperationalError is turned into StoreUnavailable, the rest of sqlite3.Error isn't"""

    with connection() as conn:
        conn.execute("select 1")


def hushed() -> None:
    with quiet() as conn:
        conn.execute("select 1")


def unguarded() -> None:
    with loose() as conn:
        conn.execute("select 1")


def both() -> None:
    """the first manager is the outer one"""

    with quiet() as one, loose() as two:
        one.execute("select 1")
        two.execute("select 1")
