"""what an older python the project supports raises counts too. requires-python goes over
the virtual environment's python"""

from pathlib import Path


def loose(path: Path) -> Path:
    # before 3.13, a symlink loop raises RuntimeError whatever strict is
    return path.resolve()


def strict(path: Path) -> Path:
    return path.resolve(strict=True)
