"""
finding the python files to look at

with all my heart, 2025-2026, mark joshwel <mark@joshwel.co>
SPDX-License-Identifier: 0BSD
"""

from collections.abc import Iterator
from pathlib import Path

from libsightseeing import find_files

from .config import Config


def discover_python_files(
    sources: list[Path],
    config: Config,
    respect_gitignore: bool = True,
) -> Iterator[Path]:
    """
    the python files to look at

    patterns and .gitignore files are applied from the project root, so they mean
    the same wherever meadow is run from. with no sources, the current directory
    is searched using the include patterns. a directory is searched for every
    python file in it, and a file is always used

    arguments:
        `sources: list[Path]`
            source files or directories
        `config: Config`
            configuration
        `respect_gitignore: bool = True`
            respect gitignore files

    yields: `Path`
        resolved paths to python files, sorted
    """
    respect = respect_gitignore and config.respect_gitignore
    found: set[Path] = set()

    searches: list[tuple[Path, list[str]]] = []
    if not sources:
        searches.append((Path.cwd(), config.include))

    for source in sources:
        if source.is_file():
            found.add(source.resolve())
        elif source.is_dir():
            searches.append((source, []))

    for directory, include in searches:
        directory = directory.resolve()
        root = config.root.resolve()
        if not directory.is_relative_to(root):
            root = directory

        for path in find_files(
            root,
            include=include or ["*.py"],
            exclude=config.exclude,
            respect_gitignore=respect,
        ):
            if path.suffix == ".py" and path.is_relative_to(directory):
                found.add(path)

    yield from sorted(found)
