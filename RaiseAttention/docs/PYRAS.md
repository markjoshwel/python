# .pyras files

a `.pyras` file says what callables raise, for code RaiseAttention can't read or
shouldn't trust its reading of. they're read from five places, and for the same name a
later one replaces an earlier one:

1. the ones built in, from [`crates/raiseattention/knowledge`](../crates/raiseattention/knowledge)
   - `stdlib-3.15.pyras` is written by [standardstubber](../src/standardstubber), so
     don't edit it
   - `curated.pyras` is the standard library by hand, read after it
   - `packages/<package>.pyras` is other packages by hand, read with it
   - `demonic.pyras` is the builtin types by hand, read only at `demonic`. where it has
     an entry, it replaces the others at that level, and anything read after the built-in
     files replaces it. at the other levels, raising nothing and not being known come to
     the same, so it'd say nothing there
2. `raises.pyras` in the installed package's own folder, where it'd keep its `py.typed`
3. a `<package>-raises/` folder of `.pyras` files in site-packages, written for a package
   by someone else. it's what a `-stubs` package is to a type checker, and it beats the
   package's own for the same reason: whoever installed it did so on purpose
4. the project's own, by globs from its root: `knowledge = ["raises/*.pyras"]`. a glob
   that matches no file is told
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

2 and 3 are read when installed packages are, which is unless `external = false` or
`--no-external`. a file there speaks only for its own package: `keys.fetch`,
`class keys.KeysError(OSError)`, `allow keys.KeysError`. a line that names anything else
is left out, since a package mustn't be able to silence another's exceptions, and so is a
`duck` line, since a method's name is anyone's

a line that's left out, or can't be read, is told with its file and line, and the rest of
the file is still read. like an ignore that stops nothing, it fails `check`, and the
language server puts it on that line

## lines

one thing per line. `#` starts a comment

| line | means |
| --- | --- |
| `json.loads: json.JSONDecodeError` | calling it can raise these |
| `pathlib.Path.exists: -` | calling it raises nothing worth telling |
| `open -> io.TextIOWrapper` | calling it returns one of these |
| `pathlib.Path.parent = pathlib.Path` | the attribute is one of these |
| `class json.JSONDecodeError(ValueError)` | an exception class and its bases |
| `alias socket.timeout TimeoutError` | another name for a class |
| `duck read_text: pathlib.Path.read_text` | a method name telling enough to go by, whatever it's called on |
| `calls map filter sorted` | callables that call the functions they're given |
| `modules abc contextlib` | modules that are always there, so a `lazy import` of one can't fail |
| `allow click.ClickException` | classes something else catches for you |

`os.{remove,unlink}: OSError` is both lines at once, and a name with two pairs of braces is
every pairing

a class after `->` or `=` may say what's in it, which `demonic` goes by: `list[str]`,
`tuple[str, str, str]`, `tuple[str, ...]`, `dict[str, int]`, or anything else with one,
`Iterator[tuple[str, list[str]]]`

## names

- a callable is named in full: `subprocess.run`, `pathlib.Path.read_text`, a bare `open`
  for a builtin
- a class is named by its top-level package and its own name, wherever in the package it
  lives: `json.JSONDecodeError`, `requests.HTTPError`, a bare `OSError` for a builtin
- an entry speaks for its name, and the source isn't read for it. where a package has
  any entries, the rest of it is still read
- but a class with an entry for any of its methods is known from its entries alone,
  however it's imported, so give each of its methods a line. name it by the module it's
  defined in, `keys.client.Client.fetch`, which is where `from keys import Client` leads

## what's raised

a list of classes, each with an optional mark and any number of guards

```text
subprocess.run: OSError, subprocess.CalledProcessError if check, subprocess.TimeoutExpired if timeout
int: ValueError! if outside, ValueError? unless literal unless numeric
next: StopIteration? unless 2
uuid.uuid1: ValueError? if node, ValueError? if 1
```

| mark | kind | told at |
| --- | --- | --- |
| `Class!` | a condition, the world's fault | `normal` |
| `Class?` | a maybe | `strict` |
| `Class~` | a bug | `pedantic` |
| `Class` | whatever the class usually is | |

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
| `since 3.14` | only from that python on, unless the project says it stops short of it. a finding says `(python 3.14+)` after the class when the project runs on older pythons too |

every guard of an item has to hold. the same class can be listed twice with different
marks and guards, as `int` and `uuid1` do

the oldest python a project runs on is the first of these that says:

1. `python = "3.11"` in its configuration
2. the lower bound of `requires-python`, under `[project]` in pyproject.toml
3. the python its virtual environment was made from: `venv`, `.venv` or `venv/`, by its
   `pyvenv.cfg`
4. the oldest python still getting security fixes, 3.11 as of december 2026

so `>=3.10` keeps `before 3.13` items and `>=3.13` drops them

the newest python is only ever what `requires-python` says, by an upper bound that names
a minor version: `<3.14`, `<=3.13`, `==3.13.*`, `~=3.13.2`. most projects have none, and
then a `since` item always holds, since they may be run on something newer. a
`.python-version` file is where a project is worked on, not all it allows, so it isn't
asked

```text
pathlib.Path.resolve: OSError if strict, RuntimeError before 3.13
zipfile.ZipFile.read: zipfile.BadZipFile, compression.ZstdError since 3.14
```

## what belongs in one

the boundary with the world: files, processes, the network, and parsing what came from
any of them. [MODEL.md](MODEL.md) has why. an entry that says a function raises
`TypeError` when it's given the wrong type is true and tells nobody anything

the other use is to say a package's source makes something look worse than it is.
fastapi's wiring raises only when the code wires it wrong, so
[`packages/fastapi.pyras`](../crates/raiseattention/knowledge/packages/fastapi.pyras)
marks what it raises `~`

for a package, take each fact from its source or its documentation, and say which
version it was read from, as [`packages/jwt.pyras`](../crates/raiseattention/knowledge/packages/jwt.pyras)
does
