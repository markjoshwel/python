# libsightseeing

find a project's root and its files, minding .gitignore,
after i needed a simple way to find files while respecting .gitignore

## installation

```text
pip install libsightseeing
```

## usage

```python
from pathlib import Path

from libsightseeing import find_files, find_project_root

# the nearest directory up from here with a .git or pyproject.toml in it
root = find_project_root() or Path.cwd()

# or, the nearest one with your tool's configuration in it
root = find_project_root(markers=["mytool.toml", "pyproject.toml"]) or Path.cwd()

# then the files under it
files = find_files(
    root,
    include=["src/**/*.py", "tests/**/*.py"],
    exclude=["build", "dist"],
    respect_gitignore=True,
)
```

there are just the two functions:

- `find_project_root(start=".", markers=(".git", "pyproject.toml"))` \
  the nearest directory at or above `start` that has any of the markers in it,
  or `None`

- `find_files(root=".", include=None, exclude=None, respect_gitignore=True)` \
  sorted, resolved paths of the files under `root`

## patterns

include and exclude patterns are gitignore-style, and relative to `root`:

- `*.py` matches python files anywhere
- `src/**/*.py` matches python files anywhere under `src`
- `src/*.py` matches python files directly in `src` only
- `build` leaves out any file or directory called `build`

leaving out `include` finds every file. leaving out `exclude` leaves out
`.git` and `.venv`; passing your own replaces those, so add them back if you
want them gone too.

## .gitignore

with `respect_gitignore=True`, files are left out the way git would:

- `.gitignore` files in `root` and below apply to what is under them
- `.gitignore` files above `root` apply too, up to the repository root
  (the nearest directory with a `.git`), so searching a subdirectory gives
  the same answer as searching the whole repository would for it
- a deeper `.gitignore` wins over a shallower one, so `!pattern` in a
  subdirectory can bring back a file a parent ignored
- the repository's `.git/info/exclude` applies too, below every `.gitignore`

excluded and ignored directories are never walked into, so a large
`node_modules` or `.venv` costs nothing. symlinked directories aren't followed
either, as git doesn't follow them.

the one thing git reads that libsightseeing doesn't is your global gitignore
(`core.excludesFile`), as that means reading git's configuration.

## licence

libsightseeing is unencumbered, free-as-in-freedom, and is dual-licenced under
The Unlicense or the BSD Zero Clause License. (SPDX: `Unlicense OR 0BSD`)

you are free to use the software as you wish, without any restrictions or
obligations, subject only to the warranty disclaimers in the licence text
of your choosing.
