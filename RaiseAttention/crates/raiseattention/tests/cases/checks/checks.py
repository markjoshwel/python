"""a check that rules an exception out, and checks that don't"""

import os
from pathlib import Path


def relative(path: Path, base: Path) -> str:
    if path.is_relative_to(base):
        return path.relative_to(base).as_posix()
    return path.as_posix()


def leaves_early(path: Path, base: Path) -> str:
    if not path.is_relative_to(base):
        return ""
    return path.relative_to(base).as_posix()


def in_a_comprehension(paths: list[Path], base: Path) -> list[Path]:
    return [path.relative_to(base) for path in paths if path.is_relative_to(base)]


def smallest(numbers: list[int]) -> int:
    return min(numbers) if numbers else 0


def largest(numbers: list[int]) -> bool:
    return len(numbers) > 0 and max(numbers) > 3


def home() -> str:
    if "HOME" in os.environ:
        return os.environ["HOME"]
    return ""


def otherwise() -> str:
    if "HOME" not in os.environ:
        return ""
    else:
        return os.environ["HOME"]


# and these are still told


def unchecked(path: Path, base: Path) -> str:
    return path.relative_to(base).as_posix()


def another_path(path: Path, other: Path, base: Path) -> str:
    if path.is_relative_to(base):
        return other.relative_to(base).as_posix()
    return ""


def bound_again(path: Path, base: Path) -> str:
    if path.is_relative_to(base):
        path = path.parent.parent
        return path.relative_to(base).as_posix()
    return ""


def taken_out() -> str:
    if "HOME" in os.environ:
        os.environ.pop("HOME")
        return os.environ["HOME"]
    return ""


def later(path: Path, base: Path) -> None:
    if path.is_relative_to(base):

        def inside() -> str:
            return path.relative_to(base).as_posix()

        print(inside())


def exists(path: Path) -> str:
    if path.exists():
        return path.read_text()
    return ""


def empty(numbers: list[int]) -> int:
    return max(numbers)


def listed(base: Path) -> list[str]:
    for path in base.glob("*.txt"):
        print(path.relative_to(base))
    for path in sorted(base.joinpath("src").rglob("*")):
        print(path.relative_to(base.joinpath("src")))
    return [path.relative_to(base).as_posix() for path in base.iterdir()]


def listed_elsewhere(base: Path, other: Path) -> None:
    for path in other.glob("*"):
        print(path.relative_to(base))
