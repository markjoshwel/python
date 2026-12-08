"""a library's public functions answer to callers the project never sees"""

from pathlib import Path


def read(path: Path) -> str:
    return path.read_text()


def _read_quietly(path: Path) -> str:
    return path.read_text()


def careful(path: Path) -> str:
    try:
        return read(path) + _read_quietly(path)
    except (OSError, ValueError):
        return ""
