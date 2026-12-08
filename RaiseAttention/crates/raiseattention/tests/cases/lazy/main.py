"""a lazy import runs where its name is first used, not where it's written"""

# ra: pedantic

import contextlib

lazy import settings
lazy from settings import TEXT
lazy import json
lazy import abc
lazy import warnings
lazy from contextlib import nullcontext

# python won't have a lazy import in a try, but it will in a with, and this catches nothing
with contextlib.suppress(ImportError):
    lazy import yaml


def show() -> None:
    # settings.py's body runs here, so what it raises comes out here
    print(settings.TEXT)


def guarded() -> str:
    # settings.py's body runs here too, and what it raises is caught
    try:
        return TEXT
    except (OSError, ValueError):
        return ""


def parse(text: str) -> object:
    # and yaml may not be installed
    return yaml.safe_load(text)


def optional(text: str) -> object:
    try:
        return yaml.safe_load(text)
    except ImportError:
        return None


def shadowed(yaml: str) -> str:
    # a parameter, not the import
    return yaml.strip()


def tolerant(text: str) -> str:
    # yaml is imported when the handler's class is read, outside the try
    try:
        return text.strip()
    except yaml.YAMLError:
        return ""


def decode(text: str) -> object:
    # json is in the standard library, so importing it can't fail
    return json.loads(text)


def plain() -> object:
    # and so are these, though the standard library's documentation raises nothing from them
    warnings.warn("plain")
    with nullcontext():
        return abc.ABC
