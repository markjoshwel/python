"""what the standard library raises that a first pass at its knowledge left out"""

import os
import sys
from pathlib import Path
from sys import stdin
from urllib.parse import parse_qs


def configured() -> Path:
    # with no HOME, and no password entry for the user
    return Path("~/.config").expanduser()


def real(name: str) -> str:
    return os.path.realpath(name, strict=True)


def loose(name: str) -> str:
    return os.path.realpath(name)


def query(text: str) -> dict[str, list[str]]:
    return parse_qs(text, strict_parsing=True)


def lenient(text: str) -> dict[str, list[str]]:
    return parse_qs(text)


def piped() -> str:
    return stdin.read() + sys.stdin.readline()
