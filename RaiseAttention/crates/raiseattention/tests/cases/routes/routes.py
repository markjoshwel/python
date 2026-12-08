"""one origin with many ways out, which have to come out in the same order every time"""

from pathlib import Path


def read(path: Path) -> str:
    return path.read_text()


def middle(path: Path) -> str:
    return read(path)


def deep(path: Path) -> str:
    return middle(path)


def zeta() -> None:
    read(Path("z"))


def alpha() -> None:
    read(Path("a"))


def mu() -> None:
    middle(Path("m"))


def beta() -> None:
    deep(Path("b"))


def kappa() -> None:
    middle(Path("k"))
