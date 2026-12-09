"""at demonic, what the annotations and the values already say is enough to see a call"""

import json
import os
import sys
from pathlib import Path
from typing import Generic, NoReturn, TypeVar, cast

T = TypeVar("T")


# a class given its parameters is no index into anything
class Box(Generic[T]):
    pass


def cast_to(text: str) -> str:
    payload = cast(dict[str, str], json.loads(text))
    return payload.get("name", "").strip()


def sliced(args: list[str]) -> int:
    count = 0
    for item in args[1:]:
        if item.startswith("--"):
            count += 1
    return count


def letters(text: str) -> int:
    count = 0
    for letter in text:
        if letter.isupper():
            count += 1
    return count


def made_a_path(start: str | Path = ".") -> Path:
    start = Path(start)
    if start.is_file():
        start = start.parent
    for directory in (start, *start.parents):
        if directory.joinpath("pyproject.toml").exists():
            return directory
    return start


def stripped(line: str) -> str:
    line = line.strip()
    line = line.removeprefix("#")
    return line.lower()


def maybe(text: str | None) -> str:
    found = text.strip() if text else None
    return found.lower() if found is not None else ""


def pairs(found: list[tuple[Path, str]]) -> list[str]:
    names = []
    for path, name in found:
        names.append(path.as_posix() + name)
    return names


def walked(root: Path) -> int:
    count = 0
    for current, directories, filenames in os.walk(root):
        count += len(filenames) + len(directories) + len(current)
    return count


def read(path: Path) -> list[str]:
    try:
        return path.read_text(encoding="utf-8").splitlines()
    except (OSError, UnicodeDecodeError):
        return []


def _die(message: str) -> NoReturn:
    print(message, file=sys.stderr)
    raise SystemExit(1)


def first(args: list[str]) -> str:
    if not args:
        _die("missing")
    return args[0]


def exited(args: list[str]) -> str:
    if not args:
        sys.exit(1)
    return args[0]


# still told


def either(value: str | Path) -> str:
    return value.upper()


def grown(line: str) -> str:
    line = line.strip()
    line = int(line)
    return line.lower()


def emptied(args: list[str]) -> str:
    if not args:
        _die("missing")
    args.clear()
    return args[0]


def printed(args: list[str]) -> str:
    if not args:
        print("missing")
    return args[0]


def starred(pair: tuple[str, str], rest: list[str]) -> str:
    first, second = (*pair, *rest)
    return first + second
