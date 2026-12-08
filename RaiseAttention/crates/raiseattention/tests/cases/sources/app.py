"""what's known comes from five places, the later winning: what's bundled, a package's
own raises.pyras, a -raises folder written for it, the project's files, and its
configuration"""

import json
from pathlib import Path

from fetcher import close, fetch
from scanner import peek, scan


def fetched() -> bytes:
    # fetcher-raises beats fetcher's own raises.pyras, as a -stubs package beats inline types
    return fetch("https://example.org")


def closed() -> None:
    # fetcher-raises says OSError, and the project's raises/ says nothing
    close()


def scanned() -> None:
    # scanner-raises, raises/ and the configuration all say, and the configuration wins
    scan()


def peeked() -> None:
    # only scanner-raises says
    peek()


def parsed(text: str) -> object:
    # fetcher tried to say json.loads raises nothing
    return json.loads(text)


def read(path: Path) -> str:
    # and scanner tried to say what read_text is
    return path.read_text()
