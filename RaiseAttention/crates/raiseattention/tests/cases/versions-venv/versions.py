"""without requires-python, the python of the project's virtual environment"""

from pathlib import Path


def loose(path: Path) -> Path:
    # its python is 3.13, which doesn't raise RuntimeError for a symlink loop here
    return path.resolve()


def suffixed(path: Path) -> Path:
    # but before 3.14, a suffix of only a dot was a ValueError
    return path.with_suffix(".")
