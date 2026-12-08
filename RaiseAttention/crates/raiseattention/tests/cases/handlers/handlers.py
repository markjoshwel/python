"""what an except clause does and doesn't settle"""

import json
from contextlib import suppress
from pathlib import Path

READING = (OSError, UnicodeDecodeError)


class AppError(Exception):
    pass


class LoadError(AppError):
    pass


def by_subclass(path: Path) -> str:
    # FileNotFoundError is an OSError, so this doesn't catch all that read_text raises
    try:
        return path.read_text()
    except FileNotFoundError:
        return ""


def by_base(path: Path) -> str:
    try:
        return path.read_text()
    except (OSError, ValueError):
        return ""


def by_constant(path: Path) -> str:
    try:
        return path.read_text()
    except READING:
        return ""


def again(path: Path) -> str:
    try:
        return path.read_text()
    except OSError:
        print("couldn't read", path)
        raise


def again_by_name(path: Path) -> str:
    try:
        return path.read_text()
    except OSError as error:
        raise error


def translated(path: Path) -> dict:
    try:
        return json.loads(path.read_text())
    except (OSError, ValueError) as error:
        raise LoadError(str(path)) from error


def in_else(path: Path) -> dict:
    try:
        text = by_base(path)
    except AppError:
        return {}
    else:
        return json.loads(text)


def in_handler(path: Path) -> str:
    try:
        return by_base(path)
    except Exception:
        return path.with_suffix(".bak").read_text()


def suppressed(path: Path) -> None:
    with suppress(OSError):
        path.unlink()


def everything(path: Path) -> dict:
    try:
        return translated(path)
    except Exception:
        return {}


def by_ancestor(path: Path) -> dict:
    try:
        return translated(path)
    except AppError:
        return {}


def main() -> None:
    path = Path("data.json")
    print(by_subclass(path), by_base(path), by_constant(path), again(path), again_by_name(path))
    print(translated(path), in_else(path), in_handler(path), everything(path), by_ancestor(path))
    suppressed(path)


if __name__ == "__main__":
    main()
