"""a function handed to a constructor or a function, kept, and called there later"""

from collections.abc import Callable
from pathlib import Path


class Conn:
    pass


def make_connection() -> Conn:
    Path("socket").touch()
    if Path("socket").stat().st_size == 0:
        raise ValueError("no host")
    return Conn()


def other_connection() -> Conn:
    Path("other").read_text()
    return Conn()


def pooled_connection() -> Conn:
    Path("pool").read_text()
    return Conn()


class Store:
    _connect: Callable[[], Conn]

    def __init__(self, connect: Callable[[], Conn]) -> None:
        self._connect = connect

    def open(self) -> Conn | None:
        try:
            return self._connect()
        except OSError:
            return None


class Pooled(Store):
    def __init__(self) -> None:
        super().__init__(pooled_connection)


def run(job: Callable[[], None]) -> None:
    try:
        job()
    except OSError:
        pass


def work() -> None:
    Path("work").unlink()


def other_work() -> None:
    Path("other work").unlink()


Store(make_connection)
Store(connect=other_connection)
Pooled()
run(work)
run(job=other_work)


# and these are told as they were: what's kept can't be told, or isn't all that's kept


def hidden() -> Conn:
    Path("hidden").unlink()
    return Conn()


def factory() -> Callable[[], Conn]:
    return hidden


def swapped_connection() -> Conn:
    Path("swapped").unlink()
    return Conn()


def fallback() -> Conn:
    return Conn()


class Swapped:
    def __init__(self, connect: Callable[[], Conn]) -> None:
        self._connect = connect

    def reset(self) -> None:
        self._connect = fallback

    def open(self) -> Conn | None:
        try:
            return self._connect()
        except OSError:
            return None


Store(factory())
Swapped(swapped_connection)
