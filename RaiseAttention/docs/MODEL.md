# the model

what RaiseAttention tells you about, what it keeps to itself, and why

## the question

> where have i not caught exceptions?

nearly every line of python can raise. `a + b` can, `x.y` can, and so can any call. a
checker that says so is right every time and no use at all, which is what the first
RaiseAttention was: 96 findings on a small project, one of them worth reading

so the work isn't finding what can raise. it's deciding which of it is worth saying.
three questions do that

## 1. whose fault would it be?

an exception says one of two things: the world didn't cooperate, or the program is wrong

| kind | what it says | what you do about it | told at |
| --- | --- | --- | --- |
| condition | the file isn't there, the network is down, the text isn't json | catch it, somewhere | `normal` |
| maybe `?` | this value is wrong, and whose value it is can't be seen from here | check, if it came from outside | `strict` |
| bug `~` | the code is wrong: a `TypeError`, an `AttributeError`, a failed assert | fix the code. catching it hides it | `pedantic` |
| unknown `?` | a call it can't see into, or something python does that may fail: `xs[i]`, `a / b` | annotate it, check it, or say it in a `.pyras` file | `demonic` |
| exit | `SystemExit`, `KeyboardInterrupt`, `GeneratorExit` | nothing. they're meant to get out | never |

you can prove a bug absent by reading the code. you can't prove a condition absent,
because it isn't in the code, and that's why conditions are the ones a handler is for

the kind comes from the class, with what's known about the call laid over it:

- a class's own kind is the starting point: `OSError` is a condition, `KeyError` a maybe,
  `TypeError` a bug
- a `raise` in your own code is taken at its word. you wrote `raise ValueError`, so it's
  something you mean to happen, and it's a condition. a bug class stays a bug, and a bare
  `Exception` stays a maybe
- the knowledge files can say otherwise for a call: `json.loads` raising is the world's
  doing even though `JSONDecodeError` is a `ValueError`
- what an installed package raises deep inside itself is a maybe at most. it's usually
  about how the package was used, not about the world

## 2. can it happen here?

what a call is given can rule an exception out, or in

- `next(it, None)` can't raise `StopIteration`, and `subprocess.run(...)` only raises
  `CalledProcessError` with `check=True`
- `int("42")` and `re.compile("a+")` are given constants, which are right or they're bugs.
  so is any function given only constants, not a method of some object, when what it
  raises is a `ValueError` that could have been anyone's: `randint(1, 10)`
- `int(sys.argv[1])` is given text from outside, so it's a condition at any level
- `b64encode(data).rstrip(b"=").decode("ascii")` decodes nothing but ASCII, so it can't
  raise `UnicodeDecodeError`. nor can what base64's and binascii's other encoders give,
  stripped, sliced, or with only ASCII put in by `replace()`, decoded as utf-8, ascii or
  latin-1. one given `altchars`, `sep` or `alphabet` may give anything

but what it's given isn't always all of it. `path.with_name(path.name + ".partial")` is
given a fine name, and still raises for `Path("/")` or `Path(".")`, which have none, as
`with_stem()` and `with_suffix()` do. where path came from is the caller's business, so
it's a maybe

and so can a check right around it, of the same names

- `a.relative_to(b)` inside `if a.is_relative_to(b):`, or after
  `if not a.is_relative_to(b): return`, can't raise `ValueError`
- `os.environ[key]` inside `if key in os.environ:` can't raise `KeyError`
- `min(xs) if xs else 0` and `len(xs) > 0 and max(xs)` aren't of nothing
- `float(text)` once `text.isdecimal()` is checked can't raise `ValueError`, and nor can
  `int(text)` once `len(text)` is checked to be 640 or less too, since python won't read
  more digits than its limit, which can be set that low. `isdigit()` isn't enough, since
  `"²"` is a digit, and nor is `isnumeric()`, since `"½"` is numeric

an `if`, an `and`, an `or`, a ternary, or an early `return`, `raise`, `continue` or
`break` all count: `if (not text.isdecimal()) or (float(text) < 1): raise ...`

a check stops counting where what it was about could have changed: a name bound again,
something taken out of the container or the container handed to a call, a nested
function, lambda or generator that may run later. `path.exists()` doesn't rule out
`read_text()` failing, since the file can go in between

and so can where a value came from, followed a short way inside one function: through
plain assignment, lists, sets and tuples written out, comprehensions, `sorted()`, `list()`,
`set()` and `reversed()`, and loops

- `path.relative_to(root)` for a path from walking or globbing root, or a directory
  entry's name joined onto one
- `min(candidates)` of `[first, *rest]`, of a tuple `zip()` gave, or of `steps` once
  `[s for s in steps if s.busy]` was checked
- `re.search(pattern, text)` for each of a list of patterns written out

following stops where a check stops counting, and where the list could change under
another name: `more = paths`, or `paths` handed to a call

this is as far as it goes. there's no following values around to see if a key is in a
dict that was filled three functions away: that's a type checker's job, and where one
can't tell either, it's a maybe

## 3. does it get out?

a raise is a problem only if nothing ever catches it. so an exception is followed from
where it starts, up through everything that calls that, and it's told only if it reaches
a **root** with nothing in the way

a root is a place with no caller in the project to pass the problem to:

- a module's own body
- a function nothing in the project calls: a `main`, a route handler, a callback handed
  to a framework, a public function nobody uses inside

a function handed to one of the project's own runs where that calls it: `job()` in
`def run(job)`, or `self._connect()` once `__init__` has kept it there. so it isn't a
root, and a try round that call catches what it raises. it has to be handed over by name,
and the attribute bound to nothing else, or it's a root

an `import` lets nothing in where it's written. a module's body is a root of its own,
since anything may import it. a `lazy import` happens where its name is first read, so
that's where the module's body runs, and where `ImportError` comes out if the module
is neither the project's nor the standard library's. an `except` naming one of its
classes reads it too, outside that try. a handler around the `lazy import` itself catches
neither

this is where "strict or not" turns out to be two dials and not one. the level is how
much to tell. the roots are who's responsible:

- `roots = "uncalled"`, the default, suits a program. an exception may pass through any
  number of functions, as long as something catches it before it leaves
- `roots = "public"` suits a library. every public function is somewhere an exception
  leaves your hands, so each one has to catch or declare what it lets out

on the way up, an exception stops at

- an `except` that names it or a base of it, unless the handler raises it again. a
  raise again after a check of what was caught lets out only what may pass the check:
  `raise e` inside `if isinstance(e, X):`, or a bare `raise` after
  `if is_outage(e): raise Unavailable() from e`, where `is_outage` is a function of the
  project's that's nothing but a `return` of isinstance checks of its one parameter
- `with suppress(...)`
- a `try` or a `suppress` round the `yield` of a `@contextmanager` function, for what the
  body of a `with` that enters it raises
- a `raises` section in the root's docstring, which makes it part of the contract
- `# ra: ignore[X]` where it starts, on the line of a `with` it's in the body of, or on
  the root's `def` line
- the allow list: what frameworks catch for you, and what the configuration adds

a `Protocol` is the one place a type says what's raised. a call through something typed
as one raises what the protocol's own method declares in its docstring, told where the
call is, along with whatever the project's classes that fit it raise. a protocol that's
only a `__call__` is fit by a function the project passes in under it too. so a
`Callable` that says nothing can be swapped for a protocol that does

## what a finding is

one finding per **origin**: a `raise`, or a call out of your code. it's put where it
starts, because that's where the decision gets made, and it lists the ways out so you
can pick where a handler belongs

```text
store.py:88:14: uncaught OSError from path.write_bytes()
    gets out through FolderStore.put() ← upload_image() ← put_media()
```

an exception that gets out through five roots is still one finding. one that's caught on
four ways out and not the fifth is told, with the fifth

## is there a middle ground?

yes, and it's the default. `normal` tells conditions that really get out of a program,
which is short enough to read and nearly all worth acting on. the rest is opt-in and
local: a file that parses outside data can be `# ra: strict`, a library can use
`roots = "public"`, and `pedantic` is there for the curious. `demonic` is the other end,
for the few files that must never fail

## what it gives up

it's unsound on purpose. where a call can't be placed, nothing is said about it. a
checker that guesses loudly gets turned off, and one that's turned off catches nothing.
`raiseattention check --stats` says how many calls were placed, so you know how much
it's seeing

a call is placed by what a reader could tell at a glance: imports, annotations,
`x = Class()`, `self`, return types, and what going over something annotated gives.
`for name, path in found.items()` of a `dict[str, Path]` makes path a `Path`, and so do
`zip()`, `enumerate()` and `sorted()` of a `list[Path]`

## turning the silence around

`demonic` is for code that must never fail: a file or a folder of it, not a whole
project. it tells everything `pedantic` does, and turns [what it gives up](#what-it-gives-up)
around: what it can't show won't raise, it tells

- a call it can't place, or can't see into, raises `Unknown?`, said with what would let
  it see: an annotation, a return annotation, or an entry in a `.pyras` file. a function
  passed in could raise anything, so calling one is told too, as is one a class is made
  with and keeps. `except Exception` catches
  `Unknown`, and `# ra: ignore[Unknown]` ignores it
- a call through a protocol whose method has no raises section is `Unknown?` too, since
  code outside the project may fit it. a section is taken at its word, and
  `raises: nothing` is one
- what python does without a call is told, unless the check you'd write anyway rules it
  out. an `if`, a `while`, a ternary, an `and`, or an early `return`, `raise` or call of a
  `-> NoReturn` function all count, up to whatever undoes them

| what | raises | ruled out by |
| --- | --- | --- |
| `a / b`, `a // b`, `a % b`, `divmod(a, b)` | `ZeroDivisionError` | a divisor written out that isn't 0, `if b`, `b != 0`, `b > 0`, `max(b, 1)`. `%` of text formats it, and `/` of a path joins it |
| `xs[i]`, `xs[i] = x`, `del xs[i]` | `IndexError`, `KeyError` | a slice, `if xs` for `xs[0]` and `xs[-1]`, `len(xs) >= n`, `0 <= i < len(xs)`, `for i in range(len(xs))` or `enumerate(xs)`, `key in d`, `for key in d` |
| `a, b = pair`, `for a, b in pairs` | `ValueError` | a tuple of that length, written out or annotated, `partition()`, `divmod()`, `enumerate()`, `zip()`, `items()`, `len(xs) == 2` |
| `xs.pop()`, `xs.remove(x)`, `xs.index(x)`, `d.pop(k)`, `d.popitem()`, `s.remove(x)` | `IndexError`, `ValueError`, `KeyError` | `if xs`, `while xs`, `x in xs`, a default |
| `next(it)` | `StopIteration` | a default |
| `int(text)`, `float(text)` | `ValueError` | a literal, a number, `text.isdecimal()`, and for `int()`, `len(text) <= 640` too |
| `text.encode()`, `data.decode()` | `UnicodeEncodeError`, `UnicodeDecodeError` | an `errors=`, and for `decode()`, what an encoder of ASCII made |
| `assert` | `AssertionError` | nothing: it's there to fail |
| `str(x)`, `repr(x)`, `f"{x}"`, `print(x)`, `len(x)`, `a + b`, `for x in xs`, `xs[i]` on a class of the project's | what its own `__str__`, `__len__`, `__add__`, `__iter__` or `__getitem__` raises | what rules out a call |

the builtin types are known well enough not to drown it: [`demonic.pyras`](../crates/raiseattention/knowledge/demonic.pyras)
says `" ".join()`, `xs.append()`, `d.get()` and the rest raise nothing, and what each
gives back, so `text.split(",")[0].strip()` is seen all the way. it's read at `demonic`
only, since at the other levels raising nothing and not being known come to the same

values are followed no further than at the other levels, but every binding of a name has
to agree on its class, or it's unknown. a parameter annotated `str | Path` and made a
`Path` is a `Path`, and `line = line.strip()` keeps `line` a `str`. `cast(T, x)` is a `T`

what it leaves out, and why:

- `MemoryError`, `RecursionError`, `KeyboardInterrupt` and `SystemExit`: anything can
  raise the first two, and the others are meant to get out
- `TypeError` and `AttributeError` from a value of the wrong type. that's a type
  checker's, and `demonic` takes the annotations at their word
- `**` and shifts, which can overflow or be of a negative, a float that's inf or nan made
  an `int`, `range()` with a step of 0, `bytes(-1)`, and printing or writing to a closed stdout
- the comparisons, `__bool__`, `__contains__`, `__hash__`, `__getattr__`, descriptors,
  `__index__`, the reflected `__radd__` and the rest, and the async dunders
- anything inside installed code, which is told as it is at `pedantic`

so `demonic` with a strict type checker comes close to "can't fail", but it isn't a proof.
what it can't see, it says it can't see. what it leaves out above, it says nothing of

