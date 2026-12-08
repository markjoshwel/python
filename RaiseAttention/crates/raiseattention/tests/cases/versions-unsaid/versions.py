"""with nothing saying which python, the oldest that still gets security fixes"""

from pathlib import Path


def loose(path: Path) -> Path:
    # that's 3.11, which is before 3.13
    return path.resolve()
