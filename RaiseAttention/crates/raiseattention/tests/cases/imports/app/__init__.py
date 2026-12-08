"""a package that hands its names on"""

from .errors import AppError
from .store import load

__all__ = ["AppError", "load"]
