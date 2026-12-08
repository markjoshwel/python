# .pyras files

a `.pyras` file says what callables raise, for code RaiseAttention can't read or
shouldn't trust its reading of. two are built in, from
[`crates/raiseattention/knowledge`](../crates/raiseattention/knowledge):

- `stdlib-3.15.pyras` is written by [standardstubber](../src/standardstubber), so don't
  edit it
- `curated.pyras` is written by hand and read after it, so an entry there replaces the
  mined one of the same name

a project adds its own under `[tool.raiseattention.raises]`, where the key is a name and
the value is what would follow the colon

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
| `allow click.ClickException` | classes something else catches for you |

`os.{remove,unlink}: OSError` is both lines at once

## names

- a callable is named in full: `subprocess.run`, `pathlib.Path.read_text`, a bare `open`
  for a builtin
- a class is named by its top-level package and its own name, wherever in the package it
  lives: `json.JSONDecodeError`, `requests.HTTPError`, a bare `OSError` for a builtin
- an entry speaks for its name, and the source isn't read for it. where a package has
  any entries, the rest of it is still read

## what's raised

a list of classes, each with an optional mark and any number of guards

```text
subprocess.run: OSError, subprocess.CalledProcessError if check, subprocess.TimeoutExpired if timeout
int: ValueError! if outside, ValueError? unless literal unless numeric
next: StopIteration? unless 2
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
| `if outside` | only when the first argument comes straight from outside: `input()`, `sys.argv`, `os.environ` |
| `unless keyword` | unless that keyword argument is given as true |
| `unless 2` | unless there are at least that many positional arguments, or a `default=` |
| `unless literal` | unless every argument is a constant |
| `unless numeric` | unless the first argument is plainly a number |
| `unless memory` | unless the first argument is a buffer in memory: `io.BytesIO`, `io.StringIO` |
| `before 3.13` | only on pythons older than that, if the project still supports one |

every guard of an item has to hold. the same class can be listed twice with different
marks and guards, as `int` does

the oldest python a project runs on is the first of these that says:

1. `python = "3.11"` in its configuration
2. the lower bound of `requires-python`, under `[project]` in pyproject.toml
3. the python its virtual environment was made from: `venv`, `.venv` or `venv/`, by its
   `pyvenv.cfg`
4. the oldest python still getting security fixes, 3.11 as of december 2026

so `>=3.10` keeps `before 3.13` items and `>=3.13` drops them. an item for something
raised only since some version needs no guard, as the newest python raises it

```text
pathlib.Path.resolve: OSError if strict, RuntimeError before 3.13
```

## what belongs in one

the boundary with the world: files, processes, the network, and parsing what came from
any of them. [MODEL.md](MODEL.md) has why. an entry that says a function raises
`TypeError` when it's given the wrong type is true and tells nobody anything
