# RaiseAttention

> [!WARNING]
> this is a rewrite in rust, written by Claude Fable 5.2. it has tests and has been run on
> four real projects, but it's new, so expect some wrong answers

point it at a file or a project, and it tells you where you haven't caught your exceptions

- [usage](#usage)
  - [installation](#installation)
  - [on the command line](#on-the-command-line)
  - [in zed](#in-zed)
- [what it reports](#what-it-reports)
- [how much it reports](#how-much-it-reports)
- [declaring or ignoring a finding](#declaring-or-ignoring-a-finding)
- [using it within ci](#using-it-within-ci)
- [configuration](#configuration)
- [how does it know what raises?](#how-does-it-know-what-raises)
- [what it can't do](#what-it-cant-do)
- [the repository](#the-repository)
- [licence](#licence)

## usage

### installation

there are three ways to install it:

1. as a tool

   ```text
   uv tool install raiseattention
   ```

2. as a dev dependency of a project

   ```text
   uv add --dev raiseattention
   ```

3. from a clone, which needs [rust](https://rustup.rs)

   ```text
   cargo install --path crates/raiseattention
   ```

`pip install raiseattention` works too. there are wheels for macos, linux and windows,
and anywhere else it builds from source

### on the command line

```text
raiseattention check                 # the project you're in
raiseattention check src/app.py      # only report on one file
raiseattention check --level strict
raiseattention raises src/app.py     # what each function can raise, caught or not
raiseattention lsp                   # for editors
```

```text
report uncaught exceptions

Usage: raiseattention check [OPTIONS] [PATHS]...

Arguments:
  [PATHS]...  files or directories to report on (the whole project is still read) [default: .]

Options:
      --level <LEVEL>  how much to report, overriding the configuration [possible values: normal, strict, pedantic, demonic]
      --roots <ROOTS>  which functions count as roots, overriding the configuration [possible values: uncalled, public]
      --no-external    don't read installed packages' source
      --json           print json instead of text
      --stats          print how much of the project was resolved
      --unresolved     list the calls it couldn't resolve, which it reports nothing for
      --by-root        group findings by root, which is where a handler would catch them
  -h, --help           Print help
```

`check` exits with 0 if there's nothing to report, 1 if there is, and 2 if it couldn't
run (see [using it within ci](#using-it-within-ci))

### in zed

the extension is in [`editors/zed`](https://github.com/markjoshwel/python/tree/main/RaiseAttention/editors/zed). it only starts `raiseattention lsp`
for python files, so install the command first

1. in zed, open the command palette and run `zed: install dev extension`
2. pick the `editors/zed` directory of your clone

findings show up as you type, and hovering a call shows what it raises

each finding has two quick fixes:

- **declare** adds the exception to the `raises` of the docstring of the function it
  gets out of, in whatever format that docstring already uses

- **ignore** adds `# ra: ignore[OSError] why` to the line, or to the ignore that's
  already there

`why` and a docstring's `when` are placeholders for you to fill in. there's no quick fix
that adds a `try`, since what the handler does is up to you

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

other editors with language server support can run `raiseattention lsp` as well

## what it reports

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
    reaches load() ← main() ← app.py
app.py:14:9: uncaught app.ConfigError, raised here
    reaches load() ← main() ← app.py
2 uncaught exceptions
```

an exception is reported once, on the line it starts from, and only if nothing catches
it on some path out of your code

`json.JSONDecodeError` is caught, so it isn't listed. `int()` isn't listed either, since
whether it fails depends on what's in the file (that's a `--level strict` finding)

[docs/MODEL.md](https://github.com/markjoshwel/python/blob/main/RaiseAttention/docs/MODEL.md) explains how it decides

## how much it reports

| level | also reports | examples |
| --- | --- | --- |
| `normal` | conditions: things outside the program | a missing file, a network that's down, text that isn't json |
| `strict` | maybes (`?`): depends on the data | `int(text)`, `mapping[key]`, `path.relative_to(other)` |
| `pedantic` | bugs (`~`): the code is wrong | `TypeError`, `AttributeError`, `AssertionError`, `NotImplementedError` |
| `demonic` | anything it can't show is safe | a call it can't resolve (`Unknown?`), `xs[i]`, `a / b`, `a, b = pair`, `next(it)` |

`SystemExit`, `KeyboardInterrupt` and the like are never reported

`demonic` is for code that must never fail. a call it can't resolve is reported as
`Unknown?` with a hint on what would resolve it, and so are operations like indexing and
division, unless a check rules the error out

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
    reaches mean()
pay.py:4:31: uncaught Unknown? from amount.strip()
    can't tell what amount is: annotate it
    reaches mean()
pay.py:5:12: uncaught ZeroDivisionError? from total / len(amounts)
    reaches mean()
pay.py:9:12: uncaught IndexError? from names[…]
    reaches first()
4 uncaught exceptions
```

to clear all four: annotate `amounts: list[str]`, add `if not amounts: return 0.0`, put a
`try` around the `float()`, and use `names[0].title() if names else ""`

use it on a file or a folder, not a whole project. it isn't a proof either:
`MemoryError`, `RecursionError` and a `TypeError` from a wrong type are left out
([docs/MODEL.md](https://github.com/markjoshwel/python/blob/main/RaiseAttention/docs/MODEL.md#the-demonic-level) has the full list)

the level is set for the project or for some paths (see [configuration](#configuration)),
or for one file with a comment:

```python
# ra: strict
```

## declaring or ignoring a finding

there are three ways to settle a finding without catching it:

1. declare it in the docstring of the function it gets out of, which is the last one after
   `reaches`. meadow, google, numpy, sphinx and epytext formats are read

   ```python
   def main() -> None:
       """
       run the thing

       raises:
           `ConfigError`
               if the settings can't be read
       """
   ```

   for the file itself (`app.py` above), use the module's docstring at the top

2. ignore it on the line it starts from, or on the `def` line of the function it gets
   out of

   ```python
   settings = json.loads(path.read_text())  # ra: ignore[OSError, UnicodeDecodeError]
   ```

3. ignore it on a `with` line, which covers the whole body of that `with`

   ```python
   with self._connection() as store:  # ra: ignore[sqlite3.Error] an outage is the caller's
       store.execute(first)
       store.execute(second)
   ```

`# raiseattention: ignore[...]` works too. anything after the brackets is yours, for the
reason. an ignore without brackets is an error

an ignore or a `raises` entry that no longer matches anything fails the check, so they
don't pile up (except on a line with a call it couldn't resolve, where it can't be sure)

exceptions that a framework catches for you are already known: `fastapi.HTTPException`,
`click.ClickException`, `django.Http404` and so on, and anything passed to
`@app.exception_handler(...)`

## using it within ci

`check` gives the same output on every run and every platform, so it can fail a build, or
be the check a coding agent has to pass before it calls work done

| exit | means |
| --- | --- |
| 0 | nothing to report, and no stale ignores or `raises` entries |
| 1 | a finding, a stale ignore or `raises` entry, or a `.pyras` line it couldn't use |
| 2 | it couldn't run: a path that isn't there, or configuration it can't read |

```yaml
- run: raiseattention check
```

you can hold some paths to `demonic` and leave the rest as it is:

```toml
[[tool.raiseattention.overrides]]
paths = ["src/app/payments/**"]
level = "demonic"
```

`--unresolved` lists the calls it couldn't resolve, and `--by-root` groups the findings by
the root they get out of. neither changes the exit code. `--json` always has both
`findings` and `roots`

for a coding agent, something like:

```text
run `raiseattention check` and make it pass before you call the work done. for each
exception it reports:
- catch it where something can be done about it, or fix the code so it can't happen
- if letting it out is part of the function's contract, put it in the docstring's raises
- only if neither fits, `# ra: ignore[TheClass] why`, with the reason after the brackets
a stale ignore or raises entry fails the check too. remove it
```

## configuration

in `pyproject.toml` under `[tool.raiseattention]`, or in its own `raiseattention.toml`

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

`--level`, `--roots` and `--no-external` on the command line override it

dev and deploy scripts are usually the first thing to `exclude`, since each one is its
own program that's fine to stop with a traceback

## how does it know what raises?

what it knows about what raises comes from:

- **your code**, which it reads

- **the standard library**, from python 3.15's documentation. every sentence that says
  something is raised was mined into
  [`stdlib-3.15.pyras`](https://github.com/markjoshwel/python/blob/main/RaiseAttention/crates/raiseattention/knowledge/stdlib-3.15.pyras) by
  [standardstubber](https://github.com/markjoshwel/python/tree/main/RaiseAttention/src/standardstubber)

- **corrections to that**, written by hand in
  [`curated.pyras`](https://github.com/markjoshwel/python/blob/main/RaiseAttention/crates/raiseattention/knowledge/curated.pyras)

- **installed packages**, whose source it reads from your virtual environment. what they
  raise deep inside is a maybe at most. some have hand-written files in
  [`packages/`](https://github.com/markjoshwel/python/tree/main/RaiseAttention/crates/raiseattention/knowledge/packages)

- **a package's own file**: a `raises.pyras` in its folder, or a `<package>-raises/`
  folder beside it (like `py.typed` and `-stubs` packages for a type checker)

- **you**, in your own `.pyras` files via `knowledge = [...]`, or under
  `[tool.raiseattention.raises]`

[docs/PYRAS.md](https://github.com/markjoshwel/python/blob/main/RaiseAttention/docs/PYRAS.md) is the file format

## what it can't do

- it isn't a type checker. it follows imports, annotations, type aliases, `x = Class()`,
  `self`, return types, properties, overrides and protocols, and guesses by method name
  where that's safe. a call it can't resolve is skipped (except at `demonic`). `--stats`
  shows how many, and `--unresolved` which ones

- compiled extension modules that aren't in a `.pyras` file are skipped

- a function kept in a dict or a list and called from there looks uncalled. one passed to
  a function, or to a class that keeps it on the instance, is only followed when it's
  passed by name

- there's no cache on disk. it's fast enough without one

## the repository

```text
crates/raiseattention/    the checker, in rust
  knowledge/              what the standard library and some packages raise
  tests/cases/            small projects, each with its expected output
editors/zed/              the zed extension
docs/                     the model, and the .pyras format
src/standardstubber/      mines the standard library's documentation, in python
```

it lives in [markjoshwel/python](https://github.com/markjoshwel/python), beside the rest of
my common python stuff

## licence

RaiseAttention is free and unencumbered software released into the public domain, or
under the BSD Zero Clause License where that isn't possible. see [LICENCING](https://github.com/markjoshwel/python/blob/main/RaiseAttention/LICENCING)
