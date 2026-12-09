"""an except clause may name its classes through a tuple kept in a name, wherever it's kept"""

from pathlib import Path
from zipfile import BadZipFile, ZipFile

from kept import SHARED

CAUGHT = (OSError, UnicodeDecodeError)
TYPED: tuple[type[Exception], ...] = (OSError, UnicodeDecodeError)
MORE = (*CAUGHT, BadZipFile)
NOTHING_USEFUL: tuple[type[Exception], ...] = (KeyError,)


def plain() -> str:
    try:
        return Path("b").read_text()
    except CAUGHT:
        return ""


def typed() -> str:
    try:
        return Path("b").read_text()
    except TYPED:
        return ""


def imported() -> str:
    try:
        return Path("b").read_text()
    except SHARED:
        return ""


def nested() -> str:
    try:
        return Path("b").read_text()
    except MORE:
        return ""


def local() -> str:
    errors = (OSError, UnicodeDecodeError)
    try:
        return Path("b").read_text()
    except errors:
        return ""


def starred() -> str:
    """a starred tuple is what it holds, not everything: OSError still gets out"""
    try:
        return Path("b").read_text()
    except (ValueError, *NOTHING_USEFUL):
        return ""


def unknown(errors: tuple[type[Exception], ...]) -> str:
    """what can't be told catches nothing, so this is told"""
    try:
        return Path("b").read_text()
    except errors:
        return ""


def member() -> bytes:
    try:
        return ZipFile("x").read("y")
    except (BadZipFile, *CAUGHT):
        return b""
