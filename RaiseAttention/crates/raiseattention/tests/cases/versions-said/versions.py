"""a python the configuration names goes over requires-python"""

from pathlib import Path


def loose(path: Path) -> Path:
    # 3.13 and newer don't raise RuntimeError for a symlink loop here
    return path.resolve()


def suffixed(path: Path) -> Path:
    # a suffix that doesn't start with a dot is a ValueError on every python
    return path.with_suffix(".")
