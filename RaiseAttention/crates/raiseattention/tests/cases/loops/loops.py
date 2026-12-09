"""a loop or comprehension variable is one of what's gone over, dicts and zip() included.
stat(), samefile() and rename() aren't known by their names alone, so they're seen only
where what they're called on is"""

from collections import defaultdict
from collections.abc import Mapping
from pathlib import Path
from typing import Dict


def items(found: dict[str, Path]) -> None:
    for name, path in found.items():
        print(name.upper(), path.stat())


def values(found: Mapping[str, Path]) -> list[int]:
    return [path.stat().st_size for path in found.values()]


def keys(found: dict[Path, int], more: Dict[Path, int]) -> None:
    for path in found:
        path.stat()
    for path in more.keys():
        path.samefile("x")


def grouped(found: defaultdict[str, list[Path]]) -> None:
    for name, paths in sorted(found.items()):
        for path in paths:
            path.stat()


def zipped(sources: list[Path], targets: list[Path]) -> None:
    for source, target in zip(sources, targets):
        source.rename(target)


def counted(paths: list[Path]) -> None:
    for number, path in enumerate(paths):
        print(number, path.stat())


def reordered(paths: list[Path]) -> None:
    for path in reversed(sorted(paths)):
        path.stat()


def got(found: dict[str, Path]) -> None:
    path = found.get("a")
    if path is not None:
        path.stat()


def caught(found: dict[str, Path]) -> None:
    try:
        for path in found.values():
            path.stat()
    except OSError:
        pass


# and these are as they were: nothing says what's in the dict


def unannotated(found):
    for name, path in found.items():
        path.stat()


def literal() -> None:
    found = {"a": Path("a")}
    for path in found.values():
        path.stat()


def listing() -> dict[str, Path]:
    return {}
