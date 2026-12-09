# .pyras files

a `.pyras` file says what callables raise, for code RaiseAttention can't read, or reads
wrongly

they're read from five places. for the same name, a later one replaces an earlier one:

1. the ones built in, from [`crates/raiseattention/knowledge`](../crates/raiseattention/knowledge)
   - `stdlib-3.15.pyras` is written by [standardstubber](../src/standardstubber), so
     don't edit it
   - `curated.pyras` is hand-written corrections for the standard library, read after it
   - `packages/<package>.pyras` is hand-written, one file per package
   - `demonic.pyras` is the builtin types, hand-written and only read at `demonic`. at
     that level its entries replace the other built-in ones, and anything from 2 to 5
     replaces them
2. `raises.pyras` in the installed package's own folder, where it'd keep its `py.typed`
3. a `<package>-raises/` folder of `.pyras` files in site-packages, written for a package
   by someone else (like a `-stubs` package for a type checker). it replaces the
   package's own, since whoever installed it did so on purpose
4. the project's own, by globs from its root: `knowledge = ["raises/*.pyras"]`. a glob
   that matches no file is reported
5. `[tool.raiseattention.raises]` in the configuration, where the key is a name and the
   value is what would follow the colon

```text
.venv/lib/python3.13/site-packages/
  keys/
    __init__.py
    raises.pyras        keys' own
  scanner-raises/
    scanner.pyras       written for scanner by someone else
```

2 and 3 are read whenever installed packages are (so not with `external = false` or
`--no-external`)

a file there can only describe its own package: `keys.fetch`,
`class keys.KeysError(OSError)`, `allow keys.KeysError`. a line that names anything else
is skipped, so a package can't silence another's exceptions. a `duck` line is skipped
too, since a method name isn't the package's own

a line that's skipped or can't be parsed is reported with its file and line, and the
rest of the file is still read. like a stale ignore, it fails `check`, and the language
server shows it on that line

## what a line can say

one thing per line. `#` starts a comment

| line | means |
| --- | --- |
| `json.loads: json.JSONDecodeError` | calling it can raise these |
| `pathlib.Path.exists: -` | calling it raises nothing worth reporting |
| `open -> io.TextIOWrapper` | calling it returns one of these |
| `pathlib.Path.parent = pathlib.Path` | the attribute is one of these |
| `class json.JSONDecodeError(ValueError)` | an exception class and its bases |
| `alias socket.timeout TimeoutError` | another name for a class |
| `duck read_text: pathlib.Path.read_text` | a method name distinctive enough to match on, whatever it's called on |
| `calls map filter sorted` | callables that call the functions passed to them |
| `modules abc contextlib` | modules that always exist, so a `lazy import` of one can't fail |
| `allow click.ClickException` | classes something else catches for you |

`os.{remove,unlink}: OSError` is both lines at once, and a name with two pairs of braces
expands to every combination

a class after `->` or `=` can have type arguments, which `demonic` uses: `list[str]`,
`tuple[str, str, str]`, `tuple[str, ...]`, `dict[str, int]`,
`Iterator[tuple[str, list[str]]]`

## naming callables and classes

- a callable is named in full: `subprocess.run`, `pathlib.Path.read_text`, a bare `open`
  for a builtin
- a class is named by its top-level package and its own name, wherever in the package it
  lives: `json.JSONDecodeError`, `requests.HTTPError`, a bare `OSError` for a builtin
- an entry replaces reading the source for that name. the rest of the package is still
  read
- but a class with an entry for any of its methods is only known from its entries, so
  give each of its methods a line. name it by the module it's defined in,
  `keys.client.Client.fetch`, which is what `from keys import Client` resolves to

## what's raised

a list of classes, each with an optional mark and any number of guards

```text
subprocess.run: OSError, subprocess.CalledProcessError if check, subprocess.TimeoutExpired if timeout
int: ValueError! if outside, ValueError? unless literal unless numeric
next: StopIteration? unless 2
uuid.uuid1: ValueError? if node, ValueError? if 1
```

| mark | kind | reported at |
| --- | --- | --- |
| `Class!` | a condition | `normal` |
| `Class?` | a maybe | `strict` |
| `Class~` | a bug | `pedantic` |
| `Class` | the class's default kind | |

| guard | the exception is possible |
| --- | --- |
| `if keyword` | only when that keyword argument is given and isn't false |
| `if 1` | only when there are at least that many positional arguments |
| `if outside` | only when the first argument comes straight from outside: `input()`, `sys.argv`, `os.environ` |
| `unless keyword` | unless that keyword argument is given as true |
| `unless 2` | unless there are at least that many positional arguments, or a `default=` |
| `unless literal` | unless the first argument is a constant: a literal, or an ALL_CAPS name |
| `unless numeric` | unless the first argument is plainly a number |
| `unless memory` | unless the first argument is a buffer in memory: `io.BytesIO`, `io.StringIO` |
| `before 3.13` | only on pythons older than that, if the project still supports one |
| `since 3.14` | only from that python on, unless the project's `requires-python` stops below it. the finding says `(python 3.14+)` after the class when the project also runs on older pythons |

every guard of an item has to hold. the same class can be listed twice with different
marks and guards, like `int` and `uuid1` above

the oldest python a project runs on is taken from the first of these that's set:

1. `python = "3.11"` in its configuration
2. the lower bound of `requires-python`, under `[project]` in pyproject.toml
3. the python its virtual environment was made from: `venv`, `.venv` or `venv/`, by its
   `pyvenv.cfg`
4. the oldest python still getting security fixes, 3.11 as of december 2026

so `>=3.10` keeps `before 3.13` items and `>=3.13` drops them

the newest python only comes from an upper bound in `requires-python` that names a minor
version: `<3.14`, `<=3.13`, `==3.13.*`, `~=3.13.2`

most projects have none, and then a `since` item always applies, since the project could
be run on something newer. a `.python-version` file isn't used, since it's what the
project is developed on and not everything it allows

```text
pathlib.Path.resolve: OSError if strict, RuntimeError before 3.13
zipfile.ZipFile.read: zipfile.BadZipFile, compression.ZstdError since 3.14
```

## what belongs in one

anything that touches the outside: files, processes, the network, and parsing what came
from any of them ([MODEL.md](MODEL.md) has why). an entry that says a function raises
`TypeError` when it's given the wrong type is true, but no use

the other use is when a package's source makes something look worse than it is.
fastapi's setup code only raises when it's used wrongly, so
[`packages/fastapi.pyras`](../crates/raiseattention/knowledge/packages/fastapi.pyras)
marks what it raises `~`

for a package, take each fact from its source or its documentation, and say which
version it was read from, like [`packages/jwt.pyras`](../crates/raiseattention/knowledge/packages/jwt.pyras)
does
