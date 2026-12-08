"""
standardstubber: what the standard library raises, by its own account
  with all my heart, 2026, mark joshwel <mark@joshwel.co>
  SPDX-License-Identifier: Unlicense OR 0BSD
"""

from argparse import ArgumentParser
from importlib import import_module
from pathlib import Path
from pkgutil import walk_packages
from re import Match, Pattern
from re import compile as re_compile
from sys import stderr, stdlib_module_names, version_info
from textwrap import wrap
from typing import NamedTuple, cast
from warnings import simplefilter

__version__ = "2026.12.8"
__all__ = ["Classes", "introspect", "main", "mine", "render"]

# modules that do something when imported, or that nobody imports
UNIMPORTABLE: tuple[str, ...] = (
    "antigravity",
    "this",
    "idlelib",
    "test",
    "tkinter",
    "turtle",
    "turtledemo",
)

# directives that describe something callable, and the others that open a block of their own
CALLABLES: tuple[str, ...] = (
    "function",
    "method",
    "classmethod",
    "staticmethod",
    "class",
    "decorator",
    "coroutinefunction",
    "coroutinemethod",
    "awaitablefunction",
    "awaitablemethod",
    "abstractmethod",
)
BLOCKS: tuple[str, ...] = (
    *CALLABLES,
    "exception",
    "attribute",
    "data",
    "property",
    "versionchanged",
    "versionadded",
    "deprecated",
    "deprecated-removed",
    "audit-event",
    "seealso",
)

DIRECTIVE: Pattern[str] = re_compile(r"^(\s*)\.\. (?:py:)?([\w-]+)::\s*(.*)$")
EXCEPTION: Pattern[str] = re_compile(r":exc:`([^`]+)`")
SENTENCE: Pattern[str] = re_compile(r"(?<=[.!?:;])\s+")

# a sentence has to say something is raised, and not say that it isn't any more
RAISES: Pattern[str] = re_compile(r"(?i)rais|thrown|propagat|results? in|fails? with")
DOESNT: Pattern[str] = re_compile(
    r"(?i)no longer|instead of|rather than|not rais|never rais|without raising|doesn't raise"
    + r"|suppress|caught|catch|ignor|silently|used to|previously|subclass|alias|unless|handl"
)

# a sentence in a `versionchanged` note that says what used to be raised before that version,
# and one that says it isn't any more. "no longer supported (RuntimeError is raised)" says
# the opposite, so it's the raising that has to be no longer
FORMERLY: Pattern[str] = re_compile(
    r"(?i)previously|formerly|used to|in (?:previous|earlier|older) versions"
)
NO_LONGER: Pattern[str] = re_compile(r"(?i)no longer (?:rais|caus|trigger|throw|propagat)")
# a class that's another's alias now was never not raised, only renamed
ALIAS: Pattern[str] = re_compile(r"(?i)alias")


class Classes(NamedTuple):
    """
    the standard library's exception classes, as found by importing all of it

    attributes:
        `bases: dict[str, tuple[str, ...]]`
            each class's direct bases, by the names RaiseAttention uses:
            `json.JSONDecodeError`, or a bare `OSError` for a builtin
        `aliases: dict[str, str]`
            other names a class is reachable by: `socket.timeout` to `TimeoutError`
    """

    bases: dict[str, tuple[str, ...]]
    aliases: dict[str, str]


def _named(module: str, name: str) -> str:
    """
    the name RaiseAttention gives a class: its top-level module and its own name

    a private module that fronts for a public one counts as the public one, so
    `_queue.Empty` is `queue.Empty`

    arguments:
        `module: str`
            the module the class is in, or was found through
        `name: str`
            the class's own name

    returns: `str`
        the name, bare if the module is `builtins`
    """

    root = module.split(".")[0]
    if root.lstrip("_") in stdlib_module_names:
        root = root.lstrip("_")

    return name if root == "builtins" else f"{root}.{name}"


def introspect() -> Classes:
    """
    import every standard library module and note its exception classes

    returns: `Classes`
        the classes of the python that's running this
    """

    simplefilter("ignore")
    names: list[str] = sorted(name for name in stdlib_module_names if name not in UNIMPORTABLE)

    # packages keep their exceptions in submodules, like urllib.error and json.decoder
    for name in tuple(names):
        try:
            paths = import_module(name).__path__
        except (AttributeError, Exception):
            continue

        if not name.startswith("_"):
            names.extend(
                found.name for found in walk_packages(paths, f"{name}.", onerror=lambda _: None)
            )

    bases: dict[str, tuple[str, ...]] = {}
    seen: dict[str, str] = {}

    for name in names:
        if any(
            part in UNIMPORTABLE or part.startswith("_") and part != "__future__"
            for part in name.split(".")[1:]
        ):
            continue

        try:
            module = import_module(name)
        except BaseException:  # noqa: BLE001, some modules exit or raise anything on import
            continue

        for attribute in sorted(vars(module)):
            value = cast(object, getattr(module, attribute))
            if not (isinstance(value, type) and issubclass(value, BaseException)):
                continue

            own = _named(value.__module__, value.__name__)
            bases[own] = tuple(
                _named(base.__module__, base.__name__)
                for base in value.__bases__
                if base is not object
            )

            if not (name.startswith("_") or attribute.startswith("_")):
                _ = seen.setdefault(_named(name, attribute), own)

    aliases = {name: own for name, own in seen.items() if name != own and name not in bases}
    return Classes(bases, aliases)


def _resolve(written: str, module: str, classes: Classes) -> str | None:
    """
    the class an `:exc:` role in the docs names

    arguments:
        `written: str`
            the role's text: `OSError`, `~json.JSONDecodeError`, `.Empty`, `title <target>`
        `module: str`
            the module the docs were describing
        `classes: Classes`
            the classes that exist

    returns: `str | None`
        the class's name, or None if it's no class we know
    """

    if "<" in written:
        written = written.split("<")[1].rstrip(">")
    written = written.strip().lstrip("!~.")

    here = _named(module, written.split(".")[-1]) if module else written
    dotted = (
        _named(written.rsplit(".", 1)[0], written.split(".")[-1]) if "." in written else written
    )
    candidates = [dotted, here] if "." in written else [written, here]

    for candidate in candidates:
        candidate = classes.aliases.get(candidate, candidate)
        if candidate in classes.bases:
            return candidate

    # a bare name used far from home, if only one class answers to it
    matches = [name for name in classes.bases if name.split(".")[-1] == written.split(".")[-1]]
    return matches[0] if len(matches) == 1 else None


def _raised(text: str, module: str, classes: Classes) -> set[str]:
    """
    the exceptions a description says its callable raises

    arguments:
        `text: str`
            the description, less any blocks nested in it
        `module: str`
            the module the docs were describing
        `classes: Classes`
            the classes that exist

    returns: `set[str]`
        their names
    """

    raised: set[str] = set()

    for paragraph in text.split("\n\n"):
        for sentence in SENTENCE.split(" ".join(paragraph.split())):
            if not RAISES.search(sentence) or DOESNT.search(sentence):
                continue

            found = (
                _resolve(match.group(1), module, classes) for match in EXCEPTION.finditer(sentence)
            )
            raised.update(name for name in found if name is not None)

    return raised


def _formerly(changes: list[tuple[str, list[str]]], module: str, classes: Classes) -> set[str]:
    """
    the exceptions `versionchanged` notes say a callable raised before, as `Class before X.Y`

    a note has to say the class isn't raised any more, or name another that's raised in its
    place. one that only says it was raised before may mean it still is, for another reason
    the description doesn't mention

    arguments:
        `changes: list[tuple[str, list[str]]]`
            (version, lines of the note) for each note nested in the callable's description
        `module: str`
            the module the docs were describing
        `classes: Classes`
            the classes that exist

    returns: `set[str]`
        items for a .pyras line
    """

    formerly: set[str] = set()

    for version, note in changes:
        former: set[str] = set()
        gone: set[str] = set()
        now: set[str] = set()

        for paragraph in "\n".join(note).split("\n\n"):
            for sentence in SENTENCE.split(" ".join(paragraph.split())):
                if not RAISES.search(sentence) or ALIAS.search(sentence):
                    continue

                found = {
                    name
                    for match in EXCEPTION.finditer(sentence)
                    if (name := _resolve(match.group(1), module, classes)) is not None
                }
                if NO_LONGER.search(sentence):
                    gone.update(found)
                elif FORMERLY.search(sentence):
                    former.update(found)
                elif not DOESNT.search(sentence):
                    now.update(found)

        replaced: set[str] = former if now - former else set()
        formerly.update(f"{name} before {version}" for name in gone | replaced)

    return formerly


def _signatures(first: str, continued: list[str], module: str, parents: list[str]) -> list[str]:
    """
    the dotted names a directive describes

    arguments:
        `first: str`
            what follows the directive's `::`
        `continued: list[str]`
            further signatures on the lines right after it
        `module: str`
            the module the docs were describing
        `parents: list[str]`
            the classes the directive is nested in, outermost first

    returns: `list[str]`
        names like `pathlib.Path.read_text`, or a bare `open` for a builtin
    """

    names: list[str] = []

    for signature in (first, *continued):
        name = signature.strip().rstrip("\\").split("(")[0].split()[-1:] or [""]
        dotted = name[0].strip()
        if not dotted.replace(".", "").replace("_", "").isalnum():
            continue

        # a method nested in its class is written bare, one at the top level carries the class
        if parents and "." not in dotted:
            dotted = f"{parents[-1]}.{dotted}"
        if module and not dotted.startswith(f"{module}."):
            dotted = f"{module}.{dotted}"

        names.append(dotted)

    return names


def _close(
    open_blocks: list[tuple[int, list[str], list[str], list[tuple[str, list[str]]]]],
    depth: int,
    module: str,
    classes: Classes,
    mined: dict[str, set[str]],
) -> None:
    """
    finish every open block that's indented as deep as a line, or deeper

    arguments:
        `open_blocks: list[tuple[int, list[str], list[str], list[tuple[str, list[str]]]]]`
            (indentation, names, lines of description, `versionchanged` notes) for each
            callable we're inside of
        `depth: int`
            the indentation of the line that ends them
        `module: str`
            the module the docs were describing
        `classes: Classes`
            the classes that exist
        `mined: dict[str, set[str]]`
            where what the blocks raise is added
    """

    while open_blocks and open_blocks[-1][0] >= depth:
        _, names, description, changes = open_blocks.pop()
        raised = _raised("\n".join(description), module, classes)

        # what's still raised is raised on every version, whatever a note says
        raised.update(
            item for item in _formerly(changes, module, classes) if item.split()[0] not in raised
        )

        for name in names if raised else ():
            mined.setdefault(name, set()).update(raised)


def mine(documentation: Path, classes: Classes) -> dict[str, set[str]]:
    """
    read what every documented callable is said to raise

    arguments:
        `documentation: Path`
            cpython's `Doc` directory
        `classes: Classes`
            the classes that exist, from `introspect`

    returns: `dict[str, set[str]]`
        exception names by callable name, each maybe with `before X.Y` if a note says it was
        only raised before that version. a callable with none said isn't there
    """

    mined: dict[str, set[str]] = {}
    pages = [
        *documentation.joinpath("library").glob("*.rst"),
        *documentation.joinpath("builtins").glob("*.rst"),
    ]

    for page in sorted(pages):
        lines = page.read_text(encoding="utf-8").splitlines()
        module = ""

        # (indentation, names, lines of description, `versionchanged` notes) for each
        # callable we're inside of
        open_blocks: list[tuple[int, list[str], list[str], list[tuple[str, list[str]]]]] = []
        skipping: int | None = None
        # the lines of the `versionchanged` note being skipped, which are read on their own
        noting: list[str] | None = None

        index = 0
        while index < len(lines):
            line = lines[index]
            index += 1

            depth = len(line) - len(line.lstrip())
            directive: Match[str] | None = DIRECTIVE.match(line)

            if line.strip() and skipping is not None and depth <= skipping:
                skipping = None
                noting = None
            if line.strip():
                _close(open_blocks, depth, module, classes, mined)

            if directive is None:
                if skipping is None and open_blocks and depth > open_blocks[-1][0]:
                    open_blocks[-1][2].append(line.strip())
                elif not line.strip() and open_blocks:
                    open_blocks[-1][2].append("")
                if noting is not None:
                    noting.append(line.strip())
                continue

            kind, rest = directive.group(2), directive.group(3)

            if kind in ("module", "currentmodule"):
                module = "" if rest.strip() in ("None", "builtins") else rest.strip()
            elif kind in CALLABLES and skipping is None:
                continued: list[str] = []
                while (
                    index < len(lines)
                    and lines[index].strip()
                    and not lines[index].lstrip().startswith(":")
                ):
                    continued.append(lines[index])
                    index += 1

                parents = [
                    names[0].removeprefix(f"{module}.") for _, names, _, _ in open_blocks if names
                ]
                open_blocks.append((depth, _signatures(rest, continued, module, parents), [], []))
            elif kind in BLOCKS and skipping is None:
                skipping = depth

                if kind == "versionchanged" and open_blocks and depth > open_blocks[-1][0]:
                    version, _, said = rest.partition(" ")
                    noting = [said.strip()]
                    open_blocks[-1][3].append((version.strip(), noting))

        _close(open_blocks, 0, module, classes, mined)

    return mined


def render(version: str, modules: list[str], classes: Classes, mined: dict[str, set[str]]) -> str:
    """
    write everything out as a .pyras file

    arguments:
        `version: str`
            the python version it's all from
        `modules: list[str]`
            the standard library's top-level modules
        `classes: Classes`
            the classes that exist
        `mined: dict[str, set[str]]`
            what callables raise

    returns: `str`
        the file's text
    """

    lines = [
        f"# what python {version}'s standard library raises, by its own account",
        "#",
        "# written by standardstubber, so don't edit it: put corrections in curated.pyras,",
        "# which is read after this. the modules are sys.stdlib_module_names, the classes",
        "# come from importing every module, and the raises from every sentence of the",
        "# documentation that says something's raised",
        "",
    ]

    lines.extend(
        f"modules {line}" for line in wrap(" ".join(sorted(modules)), 92, break_on_hyphens=False)
    )
    lines.append("")

    lines.extend(
        f"class {name}({', '.join(bases)})"
        for name, bases in sorted(classes.bases.items())
        if bases
    )
    lines.append("")
    lines.extend(f"alias {name} {own}" for name, own in sorted(classes.aliases.items()))
    lines.append("")
    lines.extend(f"{name}: {', '.join(sorted(raised))}" for name, raised in sorted(mined.items()))

    return "\n".join(lines) + "\n"


def main() -> int:
    """
    the standardstubber command

    returns: `int`
        an exit code
    """

    parser = ArgumentParser(
        prog="standardstubber", description=(__doc__ or "").strip().splitlines()[0]
    )
    _ = parser.add_argument(
        "source", type=Path, help="an unpacked cpython source tree, of the python running this"
    )
    _ = parser.add_argument(
        "-o", "--output", type=Path, help="the .pyras file to write, instead of printing it"
    )
    arguments = parser.parse_args()
    source = cast(Path, arguments.source)
    output = cast(Path | None, arguments.output)

    documentation = source.joinpath("Doc")
    if not documentation.joinpath("library").is_dir():
        print(f"standardstubber: no Doc/library in {source}", file=stderr)
        return 2

    # the classes come from this interpreter, so the docs have to be the same python's
    version = f"{version_info.major}.{version_info.minor}"
    header = source.joinpath("Include/patchlevel.h")
    if header.is_file() and f'"{version}.' not in header.read_text(encoding="utf-8"):
        print(f"standardstubber: {source} isn't python {version}'s source", file=stderr)
        print("standardstubber: run me with the python the source is of", file=stderr)
        return 2

    classes = introspect()
    text = render(version, sorted(stdlib_module_names), classes, mine(documentation, classes))

    if output is None:
        print(text, end="")
    else:
        _ = output.write_text(text, encoding="utf-8")
        print(f"standardstubber: wrote {output}", file=stderr)

    return 0
