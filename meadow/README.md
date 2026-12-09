# The meadow Docstring Format

_and, the [meadoc Docstring Machine](#the-meadoc-docstring-machine)_

a plaintext-first alternative documentation string style for Python

```python
class Cake(BaseModel):
    """
    a baker's confectionery, usually baked, a lie

    attributes:
        `name: str`
            name of the cake
        `ingredients: list[Ingredient]`
            ingredients of the cake
        `baking_duration: int`
            duration of the baking process in minutes
        `baking_temperature: int = 4000`
            temperature of the baking process in degrees kelvin
    """

    name: str
    ingredients: list[Ingredient]
    baking_duration: int
    baking_temperature: int = 4000
```

why another one? it's really just for me, but I think it's an okay-ish format

- it's easy and somewhat intuitive to read and write,
  especially because it's just plaintext

- it closely follows python syntax where it should,
  which includes type annotations

**(bonus!)** it works:

- best on Zed
- okay-ish Visual Studio Code
- eh on PyCharm

## the format

### at a glance

````python
def bake(cake: Cake, oven: Oven | None = None) -> Slice:
    """
    bakes a cake, and cuts the first slice                  ← preamble

    the oven is preheated if it isn't already, and          ← body
    left on afterwards

    arguments:                                              ← incoming
        `cake: Cake`
            the cake to bake
        `oven: Oven | None = None`
            oven to use, or the kitchen's default one

    raises:                                                 ← raises
        `OvenError`
            if the oven can't reach the cake's temperature
        `ValueError`
            if the cake has no ingredients

    returns: `Slice`                                        ← returns
        the first slice

    usage:                                                  ← usage
        ```python
        first = bake(Cake(name="lie", ingredients=[], baking_duration=0))
        ```
    """
````

### sections of a docstring

| section | also written as | holds | needed when |
| ------- | --------------- | ----- | ----------- |
| preamble | | one line on what the thing is or does | always |
| body | | any text, in as many paragraphs as you like | never |
| `attributes:` | | a class's attributes | the class has any |
| `arguments:` | `parameters:` | a function's arguments, or a class's `__init__` arguments | the function takes any |
| `functions:` | | a module's functions | never, but once there, it lists every public one |
| `methods:` | | a class's methods | never, but once there, it lists every public one |
| `raises:` | | exceptions that may be raised | never |
| `yields:` | | what a generator yields | it's a generator |
| `returns:` | | what's returned | the return annotation isn't `None` |
| `usage:` | `example[s]:` | a fenced code block of examples | never |

and how they fit together:

```text
docstring
├── preamble
├── body                 before or after the details
├── details              in this order
│   ├── incoming         attributes, arguments, parameters
│   ├── outgoing         functions, methods
│   ├── raises
│   ├── yields
│   └── returns
└── usage                before or after the details
```

### how a docstring is laid out

1. a docstring starts with its preamble, one line on what the thing is or does

2. if the docstring spans lines, the preamble goes on the line after the opening
   quotes (or right after them, with
   [`multi-line-summary-on-line`](#configuration) set to 1). a docstring that
   fits on one line stays on one line

3. a section starts with its name and a colon, at the docstring's own
   indentation. a line indented further, or inside a code block, is never a
   header

4. only raises, yields and returns may have something after the colon, and only
   one declaration in backticks: ``returns: `int` ``

   so "returns: early if already reset" is reported as missing its backticks

5. declarations sit one level in, in backticks. everything one level further in
   is its description, even a line that starts with a backtick

6. a declaration may run over several lines, as long as its backticks close

7. the details go in the order above, so returns is always last. body text and
   usage go before or after the details, not in between

8. a section appears at most once

9. a preamble alone is a whole docstring when there's nothing to declare: no
   arguments or attributes, and nothing returned or yielded

   it's also enough for a property, and for a small function if you've set
   [`small-function-lines`](#configuration). but once a docstring has any of
   the details, it needs all the ones that apply

10. any other text is body text. a header close to a section name, like
    `args:`, `param:` or `throws:`, is reported as misspelled

```python
def reset() -> None:
    """forgets everything seen so far"""


def add(a: int, b: int) -> int:  # fine bare, with small-function-lines >= 1
    return a + b
```

### what goes in the backticks

what goes in the backticks depends on the section:

- **attributes, arguments and parameters** \
  a python variable declaration: `` `name: type = default` ``

- **functions and methods** \
  a `def` with the function's name: `` `def name()` ``.
  the parameters can be written out or left out

- **raises** \
  an exception class: `` `ValueError` ``

- **yields and returns** \
  a type annotation: `` `list[str]` ``.
  listing more than one means any of them, like a union

and they're checked against the code:

- incoming: every argument or attribute has to be declared, and everything
  declared has to exist
  - `self` and `cls` aren't declared
  - `*args` and `**kwargs` are declared with or without their stars
  - a class's attributes are its annotated class variables, and what's set on
    `self` in `__init__` or `__post_init__`
  - plain assignments (constants, enum members), properties, and anything
    private may be declared, but don't have to be
  - a class may also have an arguments section for its `__init__`'s
    arguments, checked the same way, but doesn't need one

- types: a declaration has a type wherever the code has one, and it has to
  match. types are compared by meaning: `Optional[X]` is `X | None`, union
  order doesn't matter, and `pathlib.Path` is `Path`

- defaults: a declaration may leave out its default, but one that's written
  has to match. defaults are compared as python, so `'x'` is `"x"`

- outgoing: only names are compared. everything listed has to exist, and every
  public function or method has to be listed, apart from properties, dunders,
  overloads, setters and deleters

- raises: not compared, as an exception can come from anything that's called

- yields and returns: compared with the return annotation. for a generator,
  yields is compared with what its `Iterator[...]` or `Generator[...]` yields,
  and documenting the whole iterator under returns instead is fine too

meadoc goes by annotations. where the code has none, there's nothing to
compare, so a function without a return annotation needs no returns

### what needs a docstring

every public class, function and method, and every module if you've turned on
[`module-docstrings`](#configuration)

private names (starting with `_`, and everything in a private class), dunder
methods like `__init__`, overloads, property setters and deleters, and
[small functions](#configuration) don't need one. a docstring that's there is
still checked, though

## frequently questioned answers

> why can body text and usage go before or after the details?

depending on what you're documenting, you may want to explain before the
details, or show usage first and say more after. whatever reads best

> what about sphinx or google style docstrings?

they're recognised as other formats and reported as such, rather than as
broken MDF. `meadoc format` leaves them alone

> what about fastapi, which cuts route descriptions at `\f`?

put the `\f` after the preamble and body, and the sections after it. fastapi
shows only what's above it, and meadoc reads it as a blank line

(pydantic models don't cut at `\f`, so theirs show in full)

```python
@router.get("/items/{item_id}")
async def read_item(item_id: int) -> Item:
    """
    reads one item
    \f
    arguments:
        `item_id: int`
            the item's id

    returns: `Item`
        the item
    """
```

> what if a declaration is really long?

you _could_ split the declaration into multiple lines, all within the same
indentation level. but unless your function takes in dozens of arguments,
a single-line declaration is preferred due to much wackier differences in
lsp popover rendering strategies across different mainstream editors

```text
methods:
    `def woah_many_argument_function(
        ...
    ) -> None`
        blah blah blah blah blah blah
```

<!-- meadoc about: end -->

---

<!-- markdownlint-disable single-h1 -->

# The meadoc Docstring Machine

<!-- markdownlint-enable -->

a docstring machine based on typing information for the
[meadow Docstring Format](#the-meadow-docstring-format)

use [uvx](https://docs.astral.sh/uv/guides/tools/), to quickly try it out

or use pip install, pipx install, or other package managers to install `meadoc`

```text
uvx meadoc check
```

## commands

```text
usage: meadoc [-h] [--version] {format,check,generate,config,about} ...

a docstring machine based on typing information for the meadow Docstring
Format

positional arguments:
  {format,check,generate,config,about}
                        available commands
    format              add missing docstrings, and rebuild outdated ones with
                        --fix-malformed
    check               report missing, malformed and outdated docstrings
    generate            write a markdown api reference
    config              print where configuration is read from, or an example
                        of it
    about               print the documentation for the meadow Docstring
                        Format

options:
  -h, --help            show this help message and exit
  --version             show program's version number and exit
```

### meadoc format

```text
meadoc format [source ...] [--fix-malformed] [--custom-todoc-message MESSAGE]
```

adds a docstring wherever one is [needed](#what-needs-a-docstring) and
missing, with `# TODOC: meadoc` in place of each description for you to write

- `--fix-malformed` \
  also fix docstrings that are outdated or out of order, by rebuilding them:
  declarations come from the code, and everything you wrote is kept. a
  preamble on the wrong line is moved, with nothing else touched

- `--custom-todoc-message MESSAGE` \
  what to write in place of each description instead

docstrings in other formats, and ones with other malformed syntax, are left
for you to fix. so is a function on a single line, like `def f(): return 1`,
as there's nowhere to put one

prints what was done to each file, and exits with 0

### meadoc check

```text
meadoc check [source ...]
```

reports every docstring that's missing, malformed or outdated, a line each,
then a summary

exits with 1 if anything was reported (after any [ignores](#ignoring-errors)),
else 0

### meadoc generate

```text
meadoc generate [source ...] [-O FILE] [-H N] [--no-toc]
```

writes a markdown api reference from your docstrings to stdout, or to a file.
docstrings without a preamble, or in other formats, are left out

- `-O --output FILE` \
  write to a file instead

- `-H --starting-header N` \
  header level of the "api reference" title, 1 to 6. modules go one level
  below it, and classes and functions one level below that. overrides
  `starting-header-level`

- `--no-toc` \
  leave out the table of contents. overrides `include-toc`

types from outside your code are linked to their documentation. standard
library ones are linked already. anything else is added to the
`external-link-reference` file with an empty url, for you to fill in:

```toml
[meadoc.generate.external-links]
"pydantic.BaseModel" = "https://docs.pydantic.dev/latest/api/base_model/"
"tomlkit.TOMLDocument" = ""
```

### meadoc config

```text
meadoc config [pyproject.toml | meadoc.toml | .meadoc.toml]
```

prints the example configuration for that file, with every key, its default,
and what it does. `--include` and `--exclude` fill in those patterns. with no
file, it says where configuration is read from

### meadoc about

prints the first half of this README, about the format itself

### shared arguments

format, check and generate all take these:

- `source` \
  files or directories to look at. a directory is searched for every python
  file in it. with no sources, meadoc uses the `include` patterns from the
  current directory

- `--include PATTERN` \
  look only at files matching this, instead of the `include` patterns

- `--exclude PATTERN` \
  also leave out files matching this, on top of the `exclude` patterns

- `--ignore CODES` \
  comma-separated [error codes or names](#what-each-error-code-means) not to report, on top of
  the `ignore` list. can be given more than once

- `-n --ignore-no-docstring` \
  same as `--ignore MDW100`

- `-o --ignore-outdated` \
  same as `--ignore MDW300`

- `-m --ignore-malformed` \
  same as `--ignore MDW200`

- `-d --disrespect-gitignore` \
  don't leave out gitignored files

- `-p --plumbing` \
  respond in json, for scripting

## configuration

configuration is read from the project root, the nearest directory at or above
the current one with any of these in it. the first one there is used:

1. `.meadoc.toml`
2. `meadoc.toml`
3. `pyproject.toml`, using `[tool.meadoc]` in place of `[meadoc]`

| key | default | what it does |
| --- | ------- | ------------ |
| `include` | `[]` | patterns of files to look at. empty means every python file |
| `exclude` | the usual[^exclude] | patterns of files to leave out. setting this replaces the defaults |
| `respect-gitignore` | `true` | leave out gitignored files |
| `module-docstrings` | `false` | check and generate module docstrings too |
| `ignore` | `[]` | [error codes or names](#what-each-error-code-means) never to report |
| `small-function-lines` | `0` | functions whose body is at most this many lines (not counting the docstring, blank lines or comments) may go without a docstring, or have only a preamble. 0 turns this off |
| `multi-line-summary-on-line` | `2` | where a multi-line docstring's preamble goes: `1` right after the opening quotes, as PEP 257 has it, or `2` on the line after |
| **`[meadoc.format]`** | | **how `meadoc format` writes docstrings** |
| `line-ending` | `"auto"` | `"auto"` keeps each file's own, else `"lf"`, `"cr-lf"` or `"native"` |
| `indent-width` | `4` | spaces per level of indentation within a docstring |
| `indent-style` | `"space"` | `"space"` or `"tab"` |
| **`[meadoc.generate]`** | | **how `meadoc generate` writes markdown** |
| `line-ending` | `"auto"` | `"auto"` follows the file being written over, or uses lf |
| `indent-width` | `2` | spaces per level of list nesting |
| `indent-style` | `"space"` | `"space"` or `"tab"` |
| `starting-header-level` | `2` | header level of the "api reference" title |
| `include-toc` | `true` | include a table of contents |
| `external-link-reference` | `"meadoc.toml"` | file to add types from outside your code to |
| `external-links` | `{}` | a table of type names to documentation urls |

[^exclude]: `.git`, `.venv`, `venv`, `build`, `dist`, `node_modules`,
    `__pycache__`, `site-packages`, and the caches and directories of other
    tools. `meadoc config meadoc.toml` prints the whole list

`include` and `exclude` patterns are gitignore-style and relative to the
project root, and .gitignore files are respected the way git does, through my
[libsightseeing](https://github.com/markjoshwel/python/tree/main/libsightseeing)
library

the `[meadoc.format]` keys fall back to ruff's, so docstrings match the code
around them

those are `indent-width`, `format.indent-style` and `format.line-ending`, from
the first of `.ruff.toml`, `ruff.toml` or `[tool.ruff]` in `pyproject.toml`, in
the project root

ruff can also format the code in your usage blocks: set
`docstring-code-format = true` under `[tool.ruff.format]`

```toml
[tool.meadoc]
include = ["src/**/*.py", "tests/**/*.py"]
ignore = ["MDW213"]
small-function-lines = 3

[tool.meadoc.generate]
starting-header-level = 3
```

## ignoring errors

there are three ways to not report something:

1. the `ignore` list in the [configuration](#configuration)

2. the [command line](#shared-arguments): `--ignore`, `-n`, `-o` and `-m`

3. a `# meadow: ignore` comment, right after the docstring, or on the
   `def`/`class` line (which is where it goes when there's no docstring)

   a bare `# meadow: ignore` ignores everything about that function or class.
   to ignore only some things, name them:
   `# meadow: ignore[<comma-separated codes or names>]`

```python
def example(a: int) -> None:
    """
    blah

    arguments:
        `b: int`
            blah
    """  # meadow: ignore[MDW311, missingFunctionArgumentDeclaration]


def tiny(a: int) -> int:  # meadow: ignore[missingDocstring]
    return a
```

codes and names mean the same thing anywhere. a category code like `MDW300`
covers its whole category, and names are matched without regard to case

## what each error code means

### MDW100 missingDocstring

| code | name | reported when |
| ---- | ---- | ------------- |
| MDW100 | missingDocstring | something that [needs a docstring](#what-needs-a-docstring) has none |
| MDW101 | notAnMdfDocstring | the docstring is empty |
| MDW102 | otherFormatDocstring | the docstring is in another format, like sphinx or google |

### MDW200 malformedMdfDocstring

| code | name | reported when |
| ---- | ---- | ------------- |
| MDW200 | malformedMdfDocstring | a section appears twice, or the file can't be read |
| MDW201 | missingPreamble | there's no preamble before the sections |
| MDW203 | invalidClassAttributeDeclaration | an attribute declaration isn't valid python |
| MDW204 | invalidFunctionDeclaration | a functions or methods entry isn't a `def` |
| MDW205 | invalidFunctionArgumentDeclaration | an argument declaration isn't valid python |
| MDW207 | invalidReturnTypeAnnotation | a yields or returns type isn't valid python |
| MDW208 | unknownRaisesClass | a raises entry isn't a class name |
| MDW209 | missingBackticks | a declaration, or what follows a header's colon, isn't in backticks |
| MDW210 | misspelledSectionName | a header is close to a section name, like `args:` |
| MDW211 | missingSectionColon | a section name is on its own without its colon |
| MDW212 | invalidIndentation | a description has no declaration above it, or an entry is indented less than the others |
| MDW213 | sectionsOutOfOrder | the details aren't in [order](#how-a-docstring-is-laid-out) |
| MDW214 | multiLineSummaryFirstLine | the preamble should be right after the opening quotes |
| MDW215 | multiLineSummarySecondLine | the preamble should be on the line after the opening quotes |
| MDW218 | duplicateClassAttributeDeclaration | an attribute is declared twice |
| MDW219 | duplicateFunctionDeclaration | a function or method is listed twice |
| MDW220 | duplicateFunctionArgumentDeclaration | an argument is declared twice |
| MDW222 | duplicateReturnTypeAnnotation | a yields or returns type is listed twice |
| MDW223 | duplicateRaisesClass | an exception is listed twice |

### MDW300 outdatedMdfDocstring

| code | name | reported when |
| ---- | ---- | ------------- |
| MDW302 | outdatedClassAttributeDeclaration | an attribute's type doesn't match the code, or is missing |
| MDW304 | outdatedFunctionArgumentDeclaration | an argument's type or default doesn't match the code, or its type is missing |
| MDW305 | outdatedReturnTypeAnnotation | a yields or returns type doesn't match the code |
| MDW309 | extraClassAttributeDeclaration | a declared attribute doesn't exist |
| MDW310 | extraFunctionDeclaration | a listed function or method doesn't exist |
| MDW311 | extraFunctionArgumentDeclaration | a declared argument doesn't exist |
| MDW313 | extraReturnTypeAnnotation | there's a yields section, but nothing is yielded |
| MDW316 | missingClassAttributeDeclaration | an attribute isn't declared |
| MDW317 | missingFunctionDeclaration | a public function or method isn't listed under functions or methods |
| MDW318 | missingFunctionArgumentDeclaration | an argument isn't declared |
| MDW323 | missingIncomingSection | there's no attributes or arguments section, but there's something to declare |
| MDW325 | missingReturnsSection | there's no returns or yields section, but something is returned or yielded |

the gaps in the numbering are codes that are never reported (nothing in the
format can cause them)

## licence

meadow and meadoc are free-as-in-freedom, licenced under the BSD Zero Clause
License. (SPDX: `0BSD`)

you are free to use the software as you wish, without any restrictions or
obligations, subject only to the warranty disclaimer in the [licence](LICENSE)
