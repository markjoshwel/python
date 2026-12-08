"""a python the configuration names goes over requires-python"""

from pathlib import Path


def loose(path: Path) -> Path:
    # 3.13 and newer don't raise RuntimeError for a symlink loop here
    return path.resolve()


def suffixed(path: Path) -> Path:
    # before 3.14, a suffix of only a dot was a ValueError
    return path.with_suffix(".")
