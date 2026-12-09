# RaiseAttention

> [!WARNING]
> this is a first cut of a rewrite, written by Claude Fable 5.2. it's been run on four
> real projects and has tests, but it isn't battle tested, so issues may arise

point it at a file or a project, and it tells you where you haven't caught your exceptions

version 2026.12.9

- [usage](#usage)
  - [installation](#installation)
  - [cli](#cli)
  - [zed](#zed)
- [what does it tell?](#what-does-it-tell)
- [how much does it tell?](#how-much-does-it-tell)
- [telling it you know](#telling-it-you-know)
- [as a gate](#as-a-gate)
- [configuration](#configuration)
- [how does it know what raises?](#how-does-it-know-what-raises)
- [what it can't do](#what-it-cant-do)
- [the repository](#the-repository)
- [licence](#licence)

## usage

### installation

```text
uv tool install raiseattention
```

```text
pip install raiseattention
```

in a project, as a dev dependency:

```text
uv add --dev raiseattention
```

there are wheels for macos, linux and windows. anywhere
else it builds from source, which needs [rust](https://rustup.rs). from a clone, that's

```text
cargo install --path crates/raiseattention
```

### cli

```text
raiseattention check                  # the project you're in
raiseattention check src/app.py       # the project, but only told about one file
raiseattention check --level strict   # the maybes too
raiseattention check --level demonic src/payments/  # and whatever it can't show won't raise
raiseattention check --json           # for programs
raiseattention check --stats          # and how much of the project it understood
raiseattention check --unplaced       # and the calls it couldn't place
raiseattention check --by-root        # grouped by the root they get out of, to see where to catch
raiseattention raises src/app.py      # what leaves each function, caught further up or not
raiseattention lsp                    # serve an editor over stdio
```

`check` exits with 0 if nothing gets out, 1 if something does, and 2 if it couldn't look.
[as a gate](#as-a-gate) has more

### zed

the extension is in [`editors/zed`](https://github.com/markjoshwel/python/tree/main/RaiseAttention/editors/zed). it starts `raiseattention lsp` for python
files, so the command has to be installed first

1. in zed, open the command palette and run `zed: install dev extension`
2. pick the `editors/zed` directory of your clone

findings show up as you type, and hovering a call says what it raises. each finding has
quick fixes, offered as code actions:

- **declare** puts what gets out in the raises of the docstring of the function it gets
  out of, in the format the docstring is already in, or meadow's for one that's new
- **ignore** writes `# ra: ignore[OSError] why` on its line, or adds to the ignore that's
  there. anything else in the comment goes after it, since the ignore has to come first

`why` and a docstring's `when` are for you to fill in. there's no fix that catches it,
since what a handler does is yours to decide, and one that only raises again catches
nothing

if the command isn't on your `PATH`, tell zed where it is:

```json
{
  "lsp": {
    "raiseattention": {
      "binary": { "path": "/path/to/raiseattention", "arguments": ["lsp"] }
    }
  }
}
```

any other editor that speaks the language server protocol can run `raiseattention lsp` too,
quick fixes and all

## what does it tell?

```python
import json
import sys
from pathlib import Path


class ConfigError(Exception):
    pass


def load(path: Path) -> dict:
    try:
        settings = json.loads(path.read_text())
    except json.JSONDecodeError as error:
        raise ConfigError(f"{path} isn't json") from error

    return settings


def port(settings: dict) -> int:
    return int(settings.get("port", 8080))


def main() -> None:
    settings = load(Path(sys.argv[1]))
    print(port(settings))


main()
```

```text
app.py:12:36: uncaught OSError, UnicodeDecodeError from path.read_text()
    gets out through load() ← main() ← app.py itself
app.py:14:9: uncaught app.ConfigError, raised here
    gets out through load() ← main() ← app.py itself
2 places let exceptions out uncaught
```

an exception is told once, where it starts, and only if there's a way for it to get all
the way out of your code. `json.JSONDecodeError` is caught, so it isn't there. `int()`
isn't either: whether that one can fail depends on what's in the file, so it waits for
`--level strict`

[docs/MODEL.md](https://github.com/markjoshwel/python/blob/main/RaiseAttention/docs/MODEL.md) is the reasoning behind all of it

## how much does it tell?

every exception is one of three kinds, by whose fault it'd be, and `demonic` adds a fourth
for what it can't see

| kind | whose fault | examples | told at |
| --- | --- | --- | --- |
| condition | the world's | a file that isn't there, a network that's down, text that isn't json | `normal` |
| maybe `?` | depends on the data | `int(text)`, `mapping[key]`, `path.relative_to(other)` | `strict` |
| bug `~` | yours | `TypeError`, `AttributeError`, `AssertionError`, `NotImplementedError` | `pedantic` |
| unknown `?` | nobody's, yet | a call it can't see into, `xs[i]`, `a / b`, `a, b = pair`, `next(it)` | `demonic` |

`SystemExit`, `KeyboardInterrupt` and the like are never told, since getting out is
what they're for

`demonic` turns the silence around, for code that must never fail. what it can't show
won't raise, it tells: a call it can't place is `Unknown?`, said with what would let it
see, and what python does without a call is told unless the check you'd write anyway
rules it out

```python
def mean(amounts) -> float:
    total = 0.0
    for amount in amounts:
        total += float(amount.strip())
    return total / len(amounts)


def first(names: list[str]) -> str:
    return names[0].title()
```

```text
pay.py:4:18: uncaught ValueError? from float()
    gets out through mean()
pay.py:4:31: uncaught Unknown? from amount.strip()
    can't tell what amount is: annotate it
    gets out through mean()
pay.py:5:12: uncaught ZeroDivisionError? from total / len(amounts)
    gets out through mean()
pay.py:9:12: uncaught IndexError? from names[…]
    gets out through first()
4 places let exceptions out uncaught
```

`amounts: list[str]`, an `if not amounts: return 0.0`, a `try` around the `float()` and
`names[0].title() if names else ""` make it say nothing

it's for a file or a folder, not a whole project. with a strict type checker it comes
close to "can't fail", but it isn't a proof: `MemoryError`, `RecursionError`, and a
`TypeError` from the wrong type are left out. [docs/MODEL.md](https://github.com/markjoshwel/python/blob/main/RaiseAttention/docs/MODEL.md#turning-the-silence-around)
has what it tells, what rules each one out, and what it leaves out

the level is set for the project, for some paths of it, or for a file:

```python
# ra: strict
```

or `# ra: demonic`, which is the way to keep it to the files that need it

## telling it you know

say it in the docstring of the function it gets out of, the last one in
`gets out through`, in meadow's format, google's, numpy's, sphinx's or epytext's

```python
def main() -> None:
    """
    run the thing

    raises:
        `ConfigError`
            if the settings can't be read
    """
```

what gets out of `app.py itself`, as in the example above, goes in the module's own
docstring, at the top of the file

```python
"""
print the port the settings say

raises:
    `OSError`
        if the settings can't be read
"""
```

or say it on the line it starts on, or the `def` line of the function it gets out of

```python
settings = json.loads(path.read_text())  # ra: ignore[OSError, UnicodeDecodeError]
```

one on a `with` line is for everything in the body of that `with`, so one decision is
said once

```python
with self._connection() as store:  # ra: ignore[sqlite3.Error] an outage is the caller's
    store.execute(first)
    store.execute(second)
```

`# raiseattention: ignore[...]` works too, and anything after the brackets is yours, for
saying why. an ignore without brackets is told off instead of obeyed

an ignore that stops nothing is told off too, and so is a class in a docstring's raises
that can't get out of what it's the docstring of, so they don't pile up. where it can't see everything,
like a line with a call it couldn't place, it keeps quiet

what a framework catches for you is known: `fastapi.HTTPException`, `click.ClickException`,
`django.Http404` and friends, and anything given to `@app.exception_handler(...)`

## as a gate

`check` is meant to fail a build, or to be what a coding agent has to pass before it
calls work done. it says the same on every run and every platform

| exit | means |
| --- | --- |
| 0 | nothing gets out, and every ignore and docstring raises still stops something |
| 1 | something gets out, an ignore or a docstring raises needs fixing, or some knowledge couldn't be used |
| 2 | it couldn't look: a path that isn't there, or configuration it can't read |

in CI:

```yaml
- run: raiseattention check
```

code that must never fail can be held to `demonic` on its own, while the rest stays as
it is

```toml
[[tool.raiseattention.overrides]]
paths = ["src/app/payments/**"]
level = "demonic"
```

a `demonic` finding is fixed like any other: annotate what it can't place, add the check,
catch it, or ignore it with a reason. `# ra: ignore[Unknown] why` ignores what it can't see

`--unplaced` lists what it isn't looking at, and `--by-root` groups the same findings by
the root they get out of, most first. neither changes the exit code. `--json` always has
both groupings: `findings`, and `roots` with each one's indices into it

what to tell a coding agent:

```text
run `raiseattention check` and make it pass before you call the work done. for each
exception it says gets out:
- catch it where something can be done about it, or fix the code so it can't happen
- if letting it out is part of the function's contract, put it in the docstring's raises
- only if neither fits, `# ra: ignore[TheClass] why`, with the reason after the brackets
an ignore or a raises entry that no longer stops anything fails the check too. remove it
```

## configuration

in `pyproject.toml` under `[tool.raiseattention]`, or in a `raiseattention.toml` of its own

```toml
[tool.raiseattention]
level = "normal"            # or "strict", "pedantic", or "demonic"
roots = "uncalled"          # or "public", if you're a library: see docs/MODEL.md
exclude = ["scripts/**"]    # files to leave out
tests = false               # test files are left out unless this is true
allow = ["app.Shutdown"]    # classes that may get out
external = true             # read installed packages to see what they raise
venv = ".venv"              # where they're installed, if it isn't found
python = "3.11"             # the oldest python it runs on, if requires-python doesn't say
knowledge = ["raises/*.pyras"]  # your own .pyras files, see docs/PYRAS.md

[[tool.raiseattention.overrides]]
paths = ["src/app/api/**"]
level = "strict"

[tool.raiseattention.raises]
"vendor.fetch" = "vendor.FetchError, TimeoutError"
```

`--level`, `--roots` and `--no-external` on the command line go over it

dev and deploy scripts are usually the first thing to `exclude`. each is a program of its
own that's meant to stop with a traceback, and every one of them is a root

## how does it know what raises?

- **your code**: it's read, raise by raise and call by call
- **the standard library**: from python 3.15's own documentation, every sentence of which
  that says something's raised was mined into
  [`stdlib-3.15.pyras`](https://github.com/markjoshwel/python/blob/main/RaiseAttention/crates/raiseattention/knowledge/stdlib-3.15.pyras) by
  [standardstubber](https://github.com/markjoshwel/python/tree/main/RaiseAttention/src/standardstubber)
- **what the documentation gets wrong or doesn't say**: by hand, in
  [`curated.pyras`](https://github.com/markjoshwel/python/blob/main/RaiseAttention/crates/raiseattention/knowledge/curated.pyras)
- **installed packages**: their source is read like yours, from your virtual environment.
  what they raise deep inside counts as a maybe at most, since it's rarely about you.
  some are known better, by hand, in [`packages/`](https://github.com/markjoshwel/python/tree/main/RaiseAttention/crates/raiseattention/knowledge/packages)
- **what a package says of itself**: a `raises.pyras` in its folder, or a
  `<package>-raises/` folder beside it, as `py.typed` and `-stubs` packages are to a type
  checker
- **anything else**: you say, in your own `.pyras` files by `knowledge = [...]`, or under
  `[tool.raiseattention.raises]`

[docs/PYRAS.md](https://github.com/markjoshwel/python/blob/main/RaiseAttention/docs/PYRAS.md) is the format of the `.pyras` files

## what it can't do

- it isn't a type checker. it follows imports, annotations, type aliases, `x = Class()`,
  `self`, return types, properties, overrides and protocols, and guesses by method name
  where that's safe. what it can't place, it says nothing about, but at `demonic`, where
  that's what it tells. `--stats` shows how much that is, and `--unplaced` which calls
- compiled extension modules that aren't in a `.pyras` file are silent
- a function kept in a dict or a list and called from there looks like nothing calls it.
  one handed to a function, or to a class that keeps it on the instance, is followed to
  where it's called only when it's handed over by name
- there's no cache on disk. it's fast enough to not want one

## the repository

```text
crates/raiseattention/    the checker, in rust
  knowledge/              what the standard library and some packages raise
  tests/cases/            small projects, each with the output it should give
editors/zed/              the zed extension
docs/                     the model, and the .pyras format
src/standardstubber/      mines the standard library's documentation, in python
```

it lives in [markjoshwel/python](https://github.com/markjoshwel/python), beside the rest of
my common python stuff

## licence

RaiseAttention is free and unencumbered software released into the public domain, or
under the BSD Zero Clause License where that isn't possible. see [LICENCING](https://github.com/markjoshwel/python/blob/main/RaiseAttention/LICENCING)
