"""a name that's fine can still be given to a path that has none

`Path("/").with_name("x")` raises ValueError, and so does `Path(".")`'s, whatever the name.
so a name built only from a literal and `path.name` doesn't make `with_name()` safe, and
nor does a suffix that starts with a dot make `with_suffix()` safe. what path is comes from
whoever called, which is what a maybe is for
"""

from os import getpid
from pathlib import Path


def partial(path: Path) -> Path:
    return path.with_name(path.name + ".partial")


def hidden(path: Path) -> Path:
    return path.with_name(f".{path.name}.partial-{getpid()}")


def suffixed(path: Path) -> Path:
    return path.with_suffix(".tmp")
