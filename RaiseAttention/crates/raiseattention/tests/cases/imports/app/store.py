from pathlib import Path

from . import errors
from .errors import MissingError as Missing


def load(name: str) -> str:
    path = Path(name)
    if not path.exists():
        raise Missing(name)
    if path.is_dir():
        raise errors.AppError(name)

    return path.read_text()
