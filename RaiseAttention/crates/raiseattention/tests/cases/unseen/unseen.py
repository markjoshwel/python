"""at demonic, a call it can't see into is told, with what would let it see"""

from collections.abc import Callable
from threading import Lock

import vendor


def unannotated(line):
    return line.strip()


def annotated(line: str) -> str:
    return line.strip().casefold()


def made():
    return "made"


def returned() -> str:
    return made().strip()


def installed(name: str) -> str:
    return vendor.fetch(name)


def known(name: str) -> str:
    return vendor.known(name)


def handed(func: Callable[[str], str]) -> str:
    return func("handed")


def caught(func: Callable[[str], str]) -> str:
    try:
        return func("caught")
    except Exception:
        return ""


def ignored(line) -> str:
    return line.strip()  # ra: ignore[Unknown] it's always text


def entered(lock) -> None:
    with lock:
        pass


def locked(lock: Lock) -> None:
    with lock:
        pass


class Failure(ValueError):
    pass


def failed() -> None:
    raise Failure("an exception class is seen into")


def disagrees(flag: bool) -> str:
    # bound to text in one place and to a list in another, it's neither
    value = "text" if flag else []
    words = "a b".split()
    words = len(words)
    return str(value) + str(words.bit_length())
