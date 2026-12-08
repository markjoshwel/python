"""without requires-python, the python of the project's virtual environment"""

from pathlib import Path


def loose(path: Path) -> Path:
    # its python is 3.13, which doesn't raise RuntimeError for a symlink loop here
    return path.resolve()


def suffixed(path: Path) -> Path:
    # but a suffix that doesn't start with a dot is a ValueError on every python
    return path.with_suffix(".")
