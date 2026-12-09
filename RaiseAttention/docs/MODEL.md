# the model

what RaiseAttention reports, what it leaves out, and why

## the question

> where have i not caught exceptions?

nearly every line of python can raise: `a + b` can, `x.y` can, and so can any call

a checker that reports all of that is always right and no use. the first RaiseAttention
did that, and gave 96 findings on a small project with one worth reading

so the work isn't finding what can raise, it's deciding which of it to report. three
questions decide that

## 1. what kind of exception is it?

an exception means either something outside the program went wrong, or the program
itself is wrong

| kind | means | what to do | reported at |
| --- | --- | --- | --- |
| condition | the file isn't there, the network is down, the text isn't json | catch it somewhere | `normal` |
| maybe `?` | a value is wrong, and it can't tell where the value came from | check it, if it came from outside | `strict` |
| bug `~` | the code is wrong: a `TypeError`, an `AttributeError`, a failed assert | fix the code (catching it hides it) | `pedantic` |
| unknown `?` | a call it can't resolve, or an operation that can fail: `xs[i]`, `a / b` | annotate it, check it, or add it to a `.pyras` file | `demonic` |
| exit | `SystemExit`, `KeyboardInterrupt`, `GeneratorExit` | nothing, they're meant to propagate | never |

you can rule a bug out by reading the code. you can't rule a condition out, since it
isn't in the code, which is why conditions are what handlers are for

the kind starts from the class and is adjusted by what's known about the call:

- each class has a default kind: `OSError` is a condition, `KeyError` a maybe,
  `TypeError` a bug

- a `raise` in your own code is treated as deliberate, so `raise ValueError` is a
  condition. a bug class stays a bug, and a bare `Exception` stays a maybe

- the knowledge files can override it for a call: `json.loads` failing is a condition,
  even though `JSONDecodeError` is a `ValueError`

- what an installed package raises deep inside itself is a maybe at most, since it's
  usually about how the package was used

## 2. can it happen here?

the arguments of a call can rule an exception out, or in:

- `next(it, None)` can't raise `StopIteration`, and `subprocess.run(...)` only raises
  `CalledProcessError` with `check=True`

- `int("42")` and `re.compile("a+")` are given constants, so a failure would be a bug.
  the same goes for any plain function (not a method) given only constants, when what it
  raises is a `ValueError`: `randint(1, 10)`

- `int(sys.argv[1])` is given text from outside, so it's a condition at any level

- `b64encode(data).rstrip(b"=").decode("ascii")` only ever decodes ASCII, so it can't
  raise `UnicodeDecodeError`. that holds for the other encoders in `base64` and
  `binascii`, through `strip()`, a slice, or a `replace()` with ASCII, when decoded as
  utf-8, ascii or latin-1. it doesn't hold when the encoder is given `altchars`, `sep` or
  `alphabet`

the arguments aren't always enough though. `path.with_name(path.name + ".partial")` is
given a valid name, but still raises for `Path("/")` or `Path(".")`, which have no name
(`with_stem()` and `with_suffix()` do the same). so it stays a maybe

a check around the call, on the same names, can rule one out too:

- `a.relative_to(b)` inside `if a.is_relative_to(b):`, or after
  `if not a.is_relative_to(b): return`, can't raise `ValueError`

- `os.environ[key]` inside `if key in os.environ:` can't raise `KeyError`

- `min(xs) if xs else 0` and `len(xs) > 0 and max(xs)` are never given an empty sequence

- `float(text)` and `int(text)` after a `text.isdecimal()` check can't raise
  `ValueError`. `isdigit()` isn't enough (`"²"` is a digit), and neither is `isnumeric()`
  (`"½"` is numeric). `int()` also refuses more than 4300 digits by default, which is
  left out the same way `MemoryError` is

an `if`, an `and`, an `or`, a ternary, or an early `return`, `raise`, `continue` or
`break` all count as a check: `if (not text.isdecimal()) or (float(text) < 1): raise ...`

a check stops counting once what it checked could have changed: the name is assigned
again, something is removed from the container, the container is passed to a call, or
the code is in a nested function, lambda or generator that may run later

`path.exists()` doesn't rule out `read_text()` failing, since the file can be removed in
between

where a value came from can rule one out as well. values are followed within one
function, through assignment, list, set and tuple literals, comprehensions, `sorted()`,
`list()`, `set()`, `reversed()` and loops:

- `path.relative_to(root)` for a path that came from walking or globbing `root`, or from
  joining a directory entry's name onto it

- `min(candidates)` of `[first, *rest]`, of a tuple from `zip()`, or of `steps` after
  `[s for s in steps if s.busy]` was checked

- `re.search(pattern, text)` for each pattern in a list literal

following stops where a check would stop counting, and where the list could change under
another name: `more = paths`, or `paths` passed to a call

that's as far as it goes. it doesn't follow values across functions to see if a key is
in a dict that was filled somewhere else. that's a type checker's job, and where one
can't tell either, it's a maybe

## 3. is it caught?

a raise only matters if nothing catches it. so each exception is followed from where it
starts, up through every caller, and it's reported only if it reaches a **root** uncaught

a root is somewhere with no caller in the project:

- a module's own body

- a function nothing in the project calls: a `main`, a route handler, a callback given to
  a framework, a public function nothing uses internally

a function passed to one of the project's own functions runs where that function calls
it: `job()` in `def run(job)`, or `self._connect()` when `__init__` kept it there. so it
isn't a root, and a `try` around that call catches what it raises. this only works when
it's passed by name, and the attribute isn't assigned anywhere else

an `import` raises nothing where it's written, and a module's body is its own root, since
anything may import it

a `lazy import` runs where its name is first read. that's where the module's body runs,
and where `ImportError` is raised if the module isn't the project's or the standard
library's. an `except` that names one of its classes counts as a read (outside that
`try`). a handler around the `lazy import` statement itself catches neither

how strict it is turns out to be two settings. the level is how much to report, and the
roots are who's responsible:

- `roots = "uncalled"` (the default) suits a program. an exception may pass through any
  number of functions, as long as something catches it before the top

- `roots = "public"` suits a library. every public function is a root, so each one has
  to catch or declare what it raises

on the way up, an exception stops at:

- an `except` that names it or one of its bases, unless the handler raises it again. a
  re-raise after a check of the caught exception only lets through what passes the check:
  `raise e` inside `if isinstance(e, X):`, or a bare `raise` after
  `if is_outage(e): raise Unavailable() from e`, where `is_outage` is a project function
  that only returns isinstance checks of its one parameter

- `with suppress(...)`

- a `try` or a `suppress` around the `yield` of a `@contextmanager` function, for what
  the body of a `with` using it raises

- a `raises` section in the root's docstring, which makes it part of the contract

- `# ra: ignore[X]` on the line it starts from, on the line of a `with` whose body it's
  in, or on the root's `def` line

- the allow list: what frameworks catch for you, plus what the configuration adds

a `Protocol` is the one place where a type says what's raised. a call through something
typed as a protocol raises what the protocol's method declares in its docstring, and
that's reported at the call, along with whatever the project's matching classes raise

a protocol with only `__call__` is also matched by project functions passed in as one.
so a `Callable`, which says nothing about exceptions, can be swapped for a protocol that
does

## what a finding is

there's one finding per **origin**: a `raise`, or a call that leaves your code. it's put
on the line it starts from, and lists the paths out so you can pick where a handler
belongs

```text
store.py:88:14: uncaught OSError from path.write_bytes()
    reaches FolderStore.put() ← upload_image() ← put_media()
```

an exception that reaches five roots is still one finding. one that's caught on four
paths and not the fifth is reported, with the fifth

## why normal is the default

`normal` reports the conditions that really go uncaught in a program. that's short
enough to read, and nearly all of it is worth acting on

the rest is opt-in and local: a file that parses outside data can be `# ra: strict`, a
library can use `roots = "public"`, and `pedantic` is there if you're curious. `demonic`
is the other extreme, for the few files that must never fail

## what it doesn't see

it's unsound on purpose. a call it can't resolve is skipped, since a checker that guesses
gets turned off. `raiseattention check --stats` shows how many calls were resolved

a call is resolved from what a reader could tell at a glance: imports, annotations,
`x = Class()`, `self`, return types, and what iterating over something annotated gives.
`for name, path in found.items()` of a `dict[str, Path]` makes `path` a `Path`, and so do
`zip()`, `enumerate()` and `sorted()` of a `list[Path]`

## the demonic level

`demonic` is for code that must never fail. use it on a file or a folder, not a whole
project

it reports everything `pedantic` does, and also everything from
[what it doesn't see](#what-it-doesnt-see): if it can't show something won't raise, it
reports it

- a call it can't resolve is `Unknown?`, with a hint on what would resolve it: an
  annotation, a return annotation, or an entry in a `.pyras` file

- calling a function that was passed in is `Unknown?` too, since it could raise anything.
  the same goes for one a class takes in `__init__` and keeps

- a call through a protocol whose method has no `raises` section is `Unknown?`, since
  code outside the project could implement it. a section is trusted as written, and
  `raises: nothing` counts as one

- an operation that can fail without a call is reported, unless a check rules it out. an
  `if`, a `while`, a ternary, an `and`, or an early `return`, `raise` or call of a
  `-> NoReturn` function all count, until something undoes them

`except Exception` catches `Unknown`, and `# ra: ignore[Unknown]` ignores it

| what | raises | ruled out by |
| --- | --- | --- |
| `a / b`, `a // b`, `a % b`, `divmod(a, b)` | `ZeroDivisionError` | a literal divisor that isn't 0, `if b`, `b != 0`, `b > 0`, `max(b, 1)`. `%` on a string and `/` on a path don't count |
| `xs[i]`, `xs[i] = x`, `del xs[i]` | `IndexError`, `KeyError` | a slice, `if xs` for `xs[0]` and `xs[-1]`, `len(xs) >= n`, `0 <= i < len(xs)`, `for i in range(len(xs))` or `enumerate(xs)`, `key in d`, `for key in d` |
| `a, b = pair`, `for a, b in pairs` | `ValueError` | a tuple of that length (literal or annotated), `partition()`, `divmod()`, `enumerate()`, `zip()`, `items()`, `len(xs) == 2` |
| `xs.pop()`, `xs.remove(x)`, `xs.index(x)`, `d.pop(k)`, `d.popitem()`, `s.remove(x)` | `IndexError`, `ValueError`, `KeyError` | `if xs`, `while xs`, `x in xs`, a default |
| `next(it)` | `StopIteration` | a default |
| `int(text)`, `float(text)` | `ValueError` | a literal, a number, `text.isdecimal()` |
| `text.encode()`, `data.decode()` | `UnicodeEncodeError`, `UnicodeDecodeError` | an `errors=`, and for `decode()`, bytes from an ASCII encoder |
| `assert` | `AssertionError` | nothing, since it's there to fail |
| `str(x)`, `repr(x)`, `f"{x}"`, `print(x)`, `len(x)`, `a + b`, `for x in xs`, `xs[i]` on a project class | whatever its `__str__`, `__len__`, `__add__`, `__iter__` or `__getitem__` raises | whatever rules out a call |

the builtin types are described in
[`demonic.pyras`](../crates/raiseattention/knowledge/demonic.pyras), so they don't flood
the output. it says `" ".join()`, `xs.append()`, `d.get()` and so on raise nothing, and
what each returns, so `text.split(",")[0].strip()` resolves all the way through. it's
only read at `demonic`, since at the other levels an unknown call is skipped anyway

values aren't followed any further than at the other levels, but every assignment to a
name has to agree on its class, or it's unknown. a parameter annotated `str | Path` and
then converted to a `Path` is a `Path`, and `line = line.strip()` keeps `line` a `str`.
`cast(T, x)` is a `T`

what it leaves out:

- `MemoryError` and `RecursionError`, since anything can raise them, and
  `KeyboardInterrupt` and `SystemExit`, which are meant to propagate

- `TypeError` and `AttributeError` from a value of the wrong type. that's a type
  checker's job, and `demonic` trusts the annotations

- `**` and shifts (which can overflow, or be given a negative), `int()` of an inf or nan
  float, `range()` with a step of 0, `bytes(-1)`, and printing or writing to a closed
  stdout

- comparisons, `__bool__`, `__contains__`, `__hash__`, `__getattr__`, descriptors,
  `__index__`, reflected methods like `__radd__`, and the async dunders

- anything inside installed code, which is reported the same as at `pedantic`

so `demonic` with a strict type checker gets close to "can't fail", but it isn't a proof
