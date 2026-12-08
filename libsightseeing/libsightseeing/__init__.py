"""
libsightseeing: find a project's root and its files, minding .gitignore
  with all my heart, 2025-2026, mark joshwel <mark@joshwel.co>
  SPDX-License-Identifier: Unlicense OR 0BSD
"""

from os import walk
from pathlib import Path

from pathspec import GitIgnoreSpec

__version__ = "2026.12.8"
__all__ = ["find_files", "find_project_root"]

DEFAULT_MARKERS: tuple[str, ...] = (".git", "pyproject.toml")
DEFAULT_EXCLUDE: tuple[str, ...] = (".git", ".venv")


def find_project_root(
    start: str | Path = ".",
    markers: list[str] | tuple[str, ...] = DEFAULT_MARKERS,
) -> Path | None:
    """
    the nearest directory at or above `start` that has any of the markers in it

    arguments:
        `start: str | Path = "."`
            where to start looking; a file starts from its directory
        `markers: list[str] | tuple[str, ...] = DEFAULT_MARKERS`
            names of files or directories that mark a project root, like a
            tool's own configuration file. by default, `.git` and
            `pyproject.toml`

    returns: `Path | None`
        the directory, or None if no directory up to the filesystem root has one

    usage:
        ```python
        root = find_project_root(markers=["meadoc.toml", "pyproject.toml"]) or Path.cwd()
        ```
    """

    start = Path(start).expanduser().resolve()
    if start.is_file():
        start = start.parent

    for directory in (start, *start.parents):
        if any(directory.joinpath(marker).exists() for marker in markers):
            return directory

    return None


def find_files(
    root: str | Path = ".",
    include: list[str] | None = None,
    exclude: list[str] | None = None,
    respect_gitignore: bool = True,
) -> list[Path]:
    """
    find files under a directory

    patterns are gitignore-style and relative to `root`: "*.py" matches
    anywhere, "src/**/*.py" only under src, and ".venv" leaves out any file
    or directory of that name. excluded and gitignored directories are not
    walked into at all

    .gitignore files are applied the way git does: those above `root` up to
    the repository root count too, and a deeper one wins over a shallower
    one, so a deeper `!pattern` can bring back what a parent ignored. the
    repository's .git/info/exclude applies below all of them

    arguments:
        `root: str | Path = "."`
            directory to search
        `include: list[str] | None = None`
            patterns a file has to match, or None for every file
        `exclude: list[str] | None = None`
            patterns to leave out, or None for [".git", ".venv"]
        `respect_gitignore: bool = True`
            whether to leave out gitignored files

    returns: `list[Path]`
        resolved paths, sorted

    usage:
        ```python
        root = find_project_root() or Path.cwd()
        files = find_files(root, include=["src/**/*.py"], exclude=["build"])
        ```
    """

    root = Path(root).expanduser().resolve()
    if not root.is_dir():
        return []

    included = GitIgnoreSpec.from_lines(include) if include else None
    excluded = GitIgnoreSpec.from_lines(DEFAULT_EXCLUDE if exclude is None else exclude)

    # (directory, rules), each directory after the ones above it,
    # as later rules win over earlier ones
    gitignores: list[tuple[Path, GitIgnoreSpec]] = []
    if respect_gitignore:
        repository = find_project_root(root, markers=[".git"])
        if repository is not None:
            _read_rules(repository, repository.joinpath(".git/info/exclude"), gitignores)
            for directory in reversed(root.parents):
                if directory.is_relative_to(repository):
                    _read_rules(directory, directory.joinpath(".gitignore"), gitignores)

    def left_out(path: Path, is_directory: bool) -> bool:
        suffix = "/" if is_directory else ""
        if excluded.match_file(path.relative_to(root).as_posix() + suffix):
            return True

        ignored = False
        for directory, rules in gitignores:
            if path.is_relative_to(directory):
                result = rules.check_file(path.relative_to(directory).as_posix() + suffix)
                if result.include is not None:
                    ignored = result.include

        return ignored

    found: list[Path] = []
    for current, directories, filenames in walk(root):
        here = Path(current)
        if respect_gitignore:
            _read_rules(here, here.joinpath(".gitignore"), gitignores)

        directories[:] = [name for name in directories if not left_out(here.joinpath(name), True)]

        for name in filenames:
            path = here.joinpath(name)
            if left_out(path, False):
                continue
            if included is None or included.match_file(path.relative_to(root).as_posix()):
                found.append(path)

    return sorted(found)


def _read_rules(
    directory: Path,
    rules_file: Path,
    gitignores: list[tuple[Path, GitIgnoreSpec]],
) -> None:
    """
    add the rules in a gitignore-style file, if it can be read

    arguments:
        `directory: Path`
            directory the rules are relative to
        `rules_file: Path`
            the .gitignore or info/exclude file
        `gitignores: list[tuple[Path, GitIgnoreSpec]]`
            the rules so far, added to in place
    """

    try:
        lines = rules_file.read_text(encoding="utf-8").splitlines()
    except (OSError, UnicodeDecodeError):
        return

    gitignores.append((directory, GitIgnoreSpec.from_lines(lines)))
