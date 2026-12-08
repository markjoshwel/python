"""
checking MDF docstrings against the code they document

with all my heart, 2025-2026, mark joshwel <mark@joshwel.co>
SPDX-License-Identifier: 0BSD

for missing docstrings, missing or extra declarations, and declarations that
no longer match the code
"""

import ast
import re
from dataclasses import dataclass, field
from pathlib import Path
from typing import cast

from typing_extensions import override

from .config import Config
from .errors import Diagnostic, DiagnosticCollection, ErrorCode
from .parser import (
    INCOMING_SECTIONS,
    OUTGOING_SECTIONS,
    SECTION_ORDER,
    FunctionDoc,
    MDFParser,
    ParameterDoc,
    ParsedDocstring,
    ReturnDoc,
    SectionItem,
    SectionType,
)

IGNORE_COMMENT = re.compile(r"#\s*meado[wc]\s*:\s*ignore(?:\[([^\]]*)\])?", re.IGNORECASE)
NOTHING_RETURNED = frozenset({"None", "NoReturn", "Never"})
ITERATOR_TYPES = frozenset(
    {
        "Iterator",
        "Iterable",
        "Generator",
        "AsyncIterator",
        "AsyncIterable",
        "AsyncGenerator",
    }
)
NOT_REQUIRED_DECORATORS = ("overload", ".setter", ".deleter")


@dataclass
class CodeElement:
    """
    a module, class, function or method, as seen in the code

    attributes:
        `name: str`
            qualified name, e.g. "MyClass.method"
        `element_type: str`
            one of 'module', 'class', 'function', 'method'
        `docstring: str | None`
            cleaned docstring text, if present
        `line_number: int`
            line of the `def` or `class` keyword
        `arguments: list[tuple[str, str | None, str | None]]`
            (name, type annotation, default) for each argument, with `*` and
            `**` prefixed to variadic ones, and self/cls left out
        `return_annotation: str | None`
            return type annotation
        `attributes: list[tuple[str, str | None]]`
            (name, type annotation) of attributes that must be documented
        `raises: list[str]`
            unused, kept for compatibility
        `ignore: bool`
            whether a bare `# meadow: ignore` comment applies to this element
        `insert_line: int`
            1-indexed line to insert a missing docstring before
        `docstring_start_line: int | None`
            1-indexed first line of the existing docstring, if present
        `docstring_end_line: int | None`
            1-indexed final line of the existing docstring, if present
        `docstring_indent: str`
            indentation to use when writing this element's docstring
        `raw_docstring: str | None`
            the docstring literal's value, uncleaned, for accurate line numbers
        `ignore_codes: set[ErrorCode]`
            codes silenced for this element by `# meadow: ignore[...]`
        `body_lines: int`
            lines of code in the body, not counting the docstring, blank lines
            and comments
        `is_generator: bool`
            whether the function yields
        `is_private: bool`
            whether the element, or a class it is in, is private
        `optional_docstring: bool`
            whether the element never needs a docstring, like dunder methods,
            overloads and property setters
        `is_property: bool`
            whether the method is a property getter, which reads like an
            attribute, so a preamble alone is enough
        `known_attributes: dict[str, str | None]`
            every attribute a class docstring may mention, required or not
        `init_arguments: list[tuple[str, str | None, str | None]]`
            a class's `__init__` arguments
        `outgoing_names: set[str]`
            names a `methods:` or `functions:` section may list
        `required_outgoing: set[str]`
            names a `methods:` or `functions:` section has to list, if there
            is one: public functions of a module, and public methods of a
            class that aren't properties, dunders, overloads, setters or deleters
    """

    name: str
    element_type: str
    docstring: str | None = None
    line_number: int = 0
    arguments: list[tuple[str, str | None, str | None]] = field(default_factory=list)
    return_annotation: str | None = None
    attributes: list[tuple[str, str | None]] = field(default_factory=list)
    raises: list[str] = field(default_factory=list)
    ignore: bool = False
    insert_line: int = 1
    docstring_start_line: int | None = None
    docstring_end_line: int | None = None
    docstring_indent: str = ""
    raw_docstring: str | None = None
    ignore_codes: set[ErrorCode] = field(default_factory=set)
    body_lines: int = 0
    is_generator: bool = False
    is_private: bool = False
    optional_docstring: bool = False
    is_property: bool = False
    known_attributes: dict[str, str | None] = field(default_factory=dict)
    init_arguments: list[tuple[str, str | None, str | None]] = field(default_factory=list)
    outgoing_names: set[str] = field(default_factory=set)
    required_outgoing: set[str] = field(default_factory=set)


def _is_private(name: str) -> bool:
    return name.startswith("_") and not name.startswith("__")


def _is_dunder(name: str) -> bool:
    return name.startswith("__") and name.endswith("__")


def _docstring_node(
    node: ast.Module | ast.ClassDef | ast.FunctionDef | ast.AsyncFunctionDef,
) -> ast.Constant | None:
    """
    the string literal that is a node's docstring, if any

    arguments:
        `node: ast.Module | ast.ClassDef | ast.FunctionDef | ast.AsyncFunctionDef`
            node to look in

    returns: `ast.Constant | None`
        the docstring literal
    """
    if not node.body:
        return None

    first = node.body[0]
    if (
        isinstance(first, ast.Expr)
        and isinstance(first.value, ast.Constant)
        and isinstance(first.value.value, str)
    ):
        return first.value

    return None


def _read_ignore(source_lines: list[str], start: int, end: int) -> tuple[bool, set[ErrorCode]]:
    """
    read `# meadow: ignore` comments from a range of lines

    a bare comment ignores everything on the element; a bracketed one,
    `# meadow: ignore[MDW311, missingDocstring]`, only ignores those codes

    arguments:
        `source_lines: list[str]`
            source code split into lines
        `start: int`
            1-indexed first line to look at
        `end: int`
            1-indexed last line to look at, inclusive

    returns: `tuple[bool, set[ErrorCode]]`
        whether everything is ignored, and the specific codes ignored
    """
    ignore_all = False
    codes: set[ErrorCode] = set()

    for line in source_lines[max(start - 1, 0) : end]:
        if "#" not in line:
            continue

        for match in IGNORE_COMMENT.finditer(line[line.index("#") :]):
            if match.group(1) is None:
                ignore_all = True
                continue
            resolved, _ = ErrorCode.resolve(match.group(1).split(","))
            codes |= resolved

    return ignore_all, codes


def _ignore_range_after(source_lines: list[str], end_line: int) -> int:
    """
    the last line of the comment block that directly follows a docstring

    arguments:
        `source_lines: list[str]`
            source code split into lines
        `end_line: int`
            1-indexed last line of the docstring

    returns: `int`
        1-indexed last line to search for ignore comments
    """
    last = end_line
    for index in range(end_line, len(source_lines)):
        stripped = source_lines[index].strip()
        if stripped and not stripped.startswith("#"):
            break
        last = index + 1
    return last


def _count_body_lines(node: ast.FunctionDef | ast.AsyncFunctionDef, source_lines: list[str]) -> int:
    """
    how many lines of code a function's body has

    arguments:
        `node: ast.FunctionDef | ast.AsyncFunctionDef`
            function to measure
        `source_lines: list[str]`
            source code split into lines

    returns: `int`
        lines that are not the docstring, blank or comment-only
    """
    statements = node.body[1:] if _docstring_node(node) else node.body
    if not statements:
        return 0

    start = statements[0].lineno
    end = node.end_lineno or statements[-1].lineno

    # a one-liner like `def f(): return 1` has its body on the def line
    if start == node.lineno:
        return 1

    count = 0
    for line in source_lines[start - 1 : end]:
        stripped = line.strip()
        if stripped and not stripped.startswith("#"):
            count += 1
    return count


def _yields(node: ast.FunctionDef | ast.AsyncFunctionDef) -> bool:
    """
    whether a function yields, not counting nested functions and classes

    arguments:
        `node: ast.FunctionDef | ast.AsyncFunctionDef`
            function to check

    returns: `bool`
        true if the function is a generator
    """
    pending: list[ast.AST] = list(node.body)
    while pending:
        current = pending.pop()
        if isinstance(current, (ast.Yield, ast.YieldFrom)):
            return True
        if isinstance(current, (ast.FunctionDef, ast.AsyncFunctionDef, ast.Lambda, ast.ClassDef)):
            continue
        pending.extend(ast.iter_child_nodes(current))
    return False


def _unparse(node: ast.expr | None) -> str | None:
    if node is None:
        return None
    return ast.unparse(node)


def _extract_arguments(
    node: ast.FunctionDef | ast.AsyncFunctionDef,
    skip_first: bool,
) -> list[tuple[str, str | None, str | None]]:
    """
    a function's arguments, with their annotations and defaults

    arguments:
        `node: ast.FunctionDef | ast.AsyncFunctionDef`
            function to read
        `skip_first: bool`
            whether to leave out the first positional argument (self or cls)

    returns: `list[tuple[str, str | None, str | None]]`
        (name, annotation, default), with `*` or `**` before variadic names
    """
    args = node.args
    positional = [*args.posonlyargs, *args.args]
    first_default = len(positional) - len(args.defaults)

    arguments: list[tuple[str, str | None, str | None]] = []
    for index, arg in enumerate(positional):
        default = args.defaults[index - first_default] if index >= first_default else None
        arguments.append((arg.arg, _unparse(arg.annotation), _unparse(default)))

    if args.vararg is not None:
        arguments.append((f"*{args.vararg.arg}", _unparse(args.vararg.annotation), None))

    for arg, default in zip(args.kwonlyargs, args.kw_defaults, strict=False):
        arguments.append((arg.arg, _unparse(arg.annotation), _unparse(default)))

    if args.kwarg is not None:
        arguments.append((f"**{args.kwarg.arg}", _unparse(args.kwarg.annotation), None))

    if skip_first and positional:
        _ = arguments.pop(0)

    return arguments


def _decorator_names(node: ast.FunctionDef | ast.AsyncFunctionDef | ast.ClassDef) -> list[str]:
    return [ast.unparse(decorator).split("(")[0] for decorator in node.decorator_list]


def _self_attributes(node: ast.FunctionDef | ast.AsyncFunctionDef) -> list[tuple[str, str | None]]:
    """
    attributes assigned on `self` in a method

    arguments:
        `node: ast.FunctionDef | ast.AsyncFunctionDef`
            method to read, usually `__init__`

    returns: `list[tuple[str, str | None]]`
        (name, annotation) of each `self.name` assignment
    """
    found: list[tuple[str, str | None]] = []

    def visit_target(target: ast.expr, annotation: str | None) -> None:
        if isinstance(target, (ast.Tuple, ast.List)):
            for element in target.elts:
                visit_target(element, None)
        elif (
            isinstance(target, ast.Attribute)
            and isinstance(target.value, ast.Name)
            and target.value.id == "self"
        ):
            found.append((target.attr, annotation))

    for statement in ast.walk(node):
        if isinstance(statement, ast.Assign):
            for target in statement.targets:
                visit_target(target, None)
        elif isinstance(statement, ast.AnnAssign):
            visit_target(statement.target, _unparse(statement.annotation))

    return found


def analyse_file(file_path: Path) -> list[CodeElement] | None:
    """
    the module, classes, functions and methods in a python file

    arguments:
        `file_path: Path`
            path to the python file

    returns: `list[CodeElement] | None`
        list of code elements, or None if the file cannot be read or parsed
    """
    try:
        source = file_path.read_text(encoding="utf-8")
        tree = ast.parse(source)
    except (OSError, UnicodeDecodeError, SyntaxError, ValueError):
        return None

    source_lines = source.splitlines()
    elements: list[CodeElement] = [_analyse_module(file_path, tree, source_lines)]

    for node in tree.body:
        if isinstance(node, ast.ClassDef):
            elements.extend(_analyse_class(node, source_lines))
        elif isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)):
            elements.append(_analyse_function(node, source_lines=source_lines))

    return elements


def _analyse_module(file_path: Path, tree: ast.Module, source_lines: list[str]) -> CodeElement:
    """
    the code element for a module

    arguments:
        `file_path: Path`
            path to the module
        `tree: ast.Module`
            parsed module
        `source_lines: list[str]`
            source code split into lines

    returns: `CodeElement`
        the module element
    """
    element = CodeElement(
        name=file_path.stem,
        element_type="module",
        docstring=ast.get_docstring(tree),
        line_number=1,
        insert_line=1,
        is_private=_is_private(file_path.stem),
        outgoing_names={
            node.name
            for node in tree.body
            if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef))
        },
        required_outgoing={
            node.name
            for node in tree.body
            if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef))
            and not _is_private(node.name)
        },
    )

    literal = _docstring_node(tree)
    if literal is not None:
        element.raw_docstring = str(literal.value)
        element.docstring_start_line = literal.lineno
        element.docstring_end_line = literal.end_lineno or literal.lineno
        element.ignore, element.ignore_codes = _read_ignore(
            source_lines,
            literal.lineno,
            _ignore_range_after(source_lines, element.docstring_end_line),
        )

    return element


def _analyse_class(node: ast.ClassDef, source_lines: list[str]) -> list[CodeElement]:
    """
    the code elements for a class and its methods

    arguments:
        `node: ast.ClassDef`
            class to analyse
        `source_lines: list[str]`
            source code split into lines

    returns: `list[CodeElement]`
        the class element followed by its method elements
    """
    required: dict[str, str | None] = {}
    known: dict[str, str | None] = {}
    methods: list[CodeElement] = []
    init_arguments: list[tuple[str, str | None, str | None]] = []

    for item in node.body:
        if isinstance(item, ast.AnnAssign) and isinstance(item.target, ast.Name):
            required[item.target.id] = _unparse(item.annotation)

        elif isinstance(item, ast.Assign):
            # plain assignments, like constants and enum members, may be
            # documented, but do not have to be
            for target in item.targets:
                if isinstance(target, ast.Name):
                    known[target.id] = None

        elif isinstance(item, (ast.FunctionDef, ast.AsyncFunctionDef)):
            decorators = _decorator_names(item)
            if "property" in decorators or any(
                name.endswith("cached_property") for name in decorators
            ):
                known[item.name] = _unparse(item.returns)
            if item.name in ("__init__", "__post_init__"):
                for name, annotation in _self_attributes(item):
                    _ = required.setdefault(name, annotation)
            if item.name == "__init__":
                init_arguments = _extract_arguments(item, skip_first=True)
            methods.append(
                _analyse_function(
                    item,
                    class_name=node.name,
                    source_lines=source_lines,
                    class_is_private=_is_private(node.name),
                )
            )

    # private attributes may be documented, but do not have to be
    known.update(required)
    required = {
        name: annotation
        for name, annotation in required.items()
        if not _is_private(name) and not _is_dunder(name)
    }

    element = CodeElement(
        name=node.name,
        element_type="class",
        docstring=ast.get_docstring(node),
        line_number=node.lineno,
        attributes=list(required.items()),
        insert_line=node.body[0].lineno if node.body else node.lineno + 1,
        docstring_indent=_indent_for_body(node, source_lines),
        is_private=_is_private(node.name),
        known_attributes=known,
        init_arguments=init_arguments,
        outgoing_names={method.name.split(".")[-1] for method in methods},
        required_outgoing={
            name
            for method in methods
            if not _is_private(name := method.name.split(".")[-1])
            and not method.optional_docstring
            and not method.is_property
        },
    )
    _attach_docstring(element, node, source_lines)

    return [element, *methods]


def _analyse_function(
    node: ast.FunctionDef | ast.AsyncFunctionDef,
    class_name: str | None = None,
    source_lines: list[str] | None = None,
    class_is_private: bool = False,
) -> CodeElement:
    """
    the code element for a function or method

    arguments:
        `node: ast.FunctionDef | ast.AsyncFunctionDef`
            function to analyse
        `class_name: str | None = None`
            name of the class this is a method of, if any
        `source_lines: list[str] | None = None`
            source code split into lines
        `class_is_private: bool = False`
            whether the containing class is private

    returns: `CodeElement`
        the function or method element
    """
    source_lines = source_lines or []
    decorators = _decorator_names(node)
    is_static = "staticmethod" in decorators

    element = CodeElement(
        name=f"{class_name}.{node.name}" if class_name else node.name,
        element_type="method" if class_name else "function",
        docstring=ast.get_docstring(node),
        line_number=node.lineno,
        arguments=_extract_arguments(node, skip_first=class_name is not None and not is_static),
        return_annotation=_unparse(node.returns),
        insert_line=node.body[0].lineno if node.body else node.lineno + 1,
        docstring_indent=_indent_for_body(node, source_lines),
        body_lines=_count_body_lines(node, source_lines),
        is_generator=_yields(node),
        is_private=_is_private(node.name) or class_is_private,
        optional_docstring=(
            _is_dunder(node.name)
            or any(decorator.endswith(NOT_REQUIRED_DECORATORS) for decorator in decorators)
        ),
        is_property=any(decorator.endswith("property") for decorator in decorators),
    )
    _attach_docstring(element, node, source_lines)

    return element


def _attach_docstring(
    element: CodeElement,
    node: ast.ClassDef | ast.FunctionDef | ast.AsyncFunctionDef,
    source_lines: list[str],
) -> None:
    """
    record where an element's docstring is, and read its ignore comments

    ignore comments are read from the `def`/`class` line (and any decorator
    or continuation lines above the body), and from just after the docstring

    arguments:
        `element: CodeElement`
            element to fill in
        `node: ast.ClassDef | ast.FunctionDef | ast.AsyncFunctionDef`
            the element's node
        `source_lines: list[str]`
            source code split into lines
    """
    first_line = node.decorator_list[0].lineno if node.decorator_list else node.lineno
    header_end = max(node.body[0].lineno - 1, node.lineno) if node.body else node.lineno
    ignore_all, codes = _read_ignore(source_lines, first_line, header_end)

    literal = _docstring_node(node)
    if literal is not None:
        element.raw_docstring = str(literal.value)
        element.docstring_start_line = literal.lineno
        element.docstring_end_line = literal.end_lineno or literal.lineno

        after_all, after_codes = _read_ignore(
            source_lines,
            element.docstring_end_line,
            _ignore_range_after(source_lines, element.docstring_end_line),
        )
        ignore_all = ignore_all or after_all
        codes |= after_codes

    element.ignore = ignore_all
    element.ignore_codes = codes


def _indent_for_body(
    node: ast.ClassDef | ast.FunctionDef | ast.AsyncFunctionDef,
    source_lines: list[str],
) -> str:
    """
    the indentation used by a class or function body

    arguments:
        `node: ast.ClassDef | ast.FunctionDef | ast.AsyncFunctionDef`
            node with a body
        `source_lines: list[str]`
            source code split into lines

    returns: `str`
        indentation string for the node body
    """
    if not node.body or not source_lines:
        return " " * 4

    body_line_index = node.body[0].lineno - 1
    if body_line_index >= len(source_lines):
        return " " * 4

    line = source_lines[body_line_index]
    indent = line[: len(line) - len(line.lstrip())]

    # a one-liner body shares the def line, so indent one level past it
    if node.body[0].lineno == node.lineno:
        return indent + " " * 4
    return indent


class _NormaliseAnnotation(ast.NodeTransformer):
    """
    rewrites annotations so equivalent spellings compare equal

    `Optional[X]` becomes `X | None`, `Union[X, Y]` becomes `X | Y`,
    and `module.Name` becomes `Name`
    """

    @override
    def visit_Attribute(self, node: ast.Attribute) -> ast.AST:
        return ast.Name(id=node.attr, ctx=ast.Load())

    @override
    def visit_Constant(self, node: ast.Constant) -> ast.AST:
        # a quoted forward reference nested in a larger annotation
        if isinstance(node.value, str):
            try:
                return cast(ast.AST, self.visit(ast.parse(node.value, mode="eval").body))
            except (SyntaxError, ValueError):  # ValueError: null bytes, before 3.12
                return node
        return node

    @override
    def visit_Subscript(self, node: ast.Subscript) -> ast.AST:
        _ = self.generic_visit(node)
        if not isinstance(node.value, ast.Name):
            return node

        if node.value.id == "Optional":
            return ast.BinOp(left=node.slice, op=ast.BitOr(), right=ast.Constant(value=None))

        if node.value.id == "Union" and isinstance(node.slice, ast.Tuple) and node.slice.elts:
            union = node.slice.elts[0]
            for element in node.slice.elts[1:]:
                union = ast.BinOp(left=union, op=ast.BitOr(), right=element)
            return union

        return node


def _union_parts(annotation: str) -> frozenset[str] | None:
    """
    the normalised members of an annotation's top-level union

    arguments:
        `annotation: str`
            annotation to split

    returns: `frozenset[str] | None`
        normalised union members, or None if the annotation does not parse
    """
    text = annotation.strip()
    if text.lower() == "none":
        return frozenset({"None"})

    try:
        tree = ast.parse(text, mode="eval").body
    except (SyntaxError, ValueError):  # ValueError: null bytes, before 3.12
        return None

    # a quoted forward reference
    if isinstance(tree, ast.Constant) and isinstance(tree.value, str):
        return _union_parts(tree.value)

    tree = cast(ast.expr, _NormaliseAnnotation().visit(tree))

    parts: list[ast.expr] = []
    pending: list[ast.expr] = [tree]
    while pending:
        current = pending.pop()
        if isinstance(current, ast.BinOp) and isinstance(current.op, ast.BitOr):
            pending.extend((current.left, current.right))
        else:
            parts.append(current)

    return frozenset(ast.unparse(part) for part in parts)


def _same_annotation(documented: str, actual: str) -> bool:
    documented_parts = _union_parts(documented)
    actual_parts = _union_parts(actual)
    if documented_parts is None or actual_parts is None:
        return " ".join(documented.split()) == " ".join(actual.split())
    return documented_parts == actual_parts


def _same_value(documented: str, actual: str) -> bool:
    try:
        return ast.unparse(ast.parse(documented, mode="eval")) == actual
    except (SyntaxError, ValueError):  # ValueError: null bytes, before 3.12
        return " ".join(documented.split()) == actual


def _yield_annotation(return_annotation: str) -> str | None:
    """
    the yielded type of an iterator or generator annotation

    arguments:
        `return_annotation: str`
            e.g. "Iterator[int]" or "Generator[int, None, None]"

    returns: `str | None`
        e.g. "int", or None if the annotation is not an iterator type
    """
    try:
        tree = ast.parse(return_annotation, mode="eval").body
    except (SyntaxError, ValueError):  # ValueError: null bytes, before 3.12
        return None

    if not isinstance(tree, ast.Subscript):
        return None

    name = ast.unparse(tree.value).split(".")[-1]
    if name not in ITERATOR_TYPES:
        return None

    yielded = tree.slice.elts[0] if isinstance(tree.slice, ast.Tuple) else tree.slice
    return ast.unparse(yielded)


def returns_value(element: CodeElement) -> bool:
    """
    whether a function returns something worth a `returns:` section

    arguments:
        `element: CodeElement`
            function or method element

    returns: `bool`
        false for generators, and for unannotated, None or NoReturn returns
    """
    annotation = element.return_annotation
    if annotation is None or element.is_generator:
        return False

    parts = _union_parts(annotation)
    return parts is None or not parts <= NOTHING_RETURNED


class MDFValidator:
    """
    validates MDF docstrings against code elements

    attributes:
        `config: Config | None`
            configuration for validation rules
        `diagnostics: DiagnosticCollection`
            collection of validation diagnostics

    usage:
        ```python
        validator = MDFValidator(config)
        diagnostics = validator.validate_file(Path("src/main.py"))

        for diag in diagnostics:
            print(diag)
        ```
    """

    config: Config | None
    diagnostics: DiagnosticCollection

    def __init__(self, config: Config | None = None) -> None:
        self.config = config
        self.diagnostics = DiagnosticCollection()
        self._ignored: set[ErrorCode] = set()
        self._pending: list[Diagnostic] = []

        if config is not None:
            self._ignored, _ = ErrorCode.resolve(config.ignore)

    def validate_file(self, file_path: Path) -> DiagnosticCollection:
        """
        check every docstring in a file

        arguments:
            `file_path: Path`
                path to the python file

        returns: `DiagnosticCollection`
            collection of all diagnostics found
        """
        self.diagnostics = DiagnosticCollection()

        elements = analyse_file(file_path)
        if elements is None:
            self.diagnostics.add(
                Diagnostic(
                    code=ErrorCode.MALFORMED_MDF_DOCSTRING,
                    message=f"failed to read or parse {file_path}",
                    line=1,
                    column=0,
                )
            )
            return self.diagnostics

        for element in elements:
            for diagnostic in self.check_element(element):
                self.diagnostics.add(diagnostic)

        return self.diagnostics

    def check_element(self, element: CodeElement) -> list[Diagnostic]:
        """
        check one element, minding ignore comments and the configuration

        arguments:
            `element: CodeElement`
                element to validate

        returns: `list[Diagnostic]`
            diagnostics that were not ignored
        """
        if element.ignore:
            return []

        self._pending = []
        self._validate_element(element)

        ignored = self._ignored | element.ignore_codes
        return [
            diagnostic
            for diagnostic in self._pending
            if not any(code.covers(diagnostic.code) for code in ignored)
        ]

    def _report(self, code: ErrorCode, message: str, line: int, column: int = 0) -> None:
        self._pending.append(Diagnostic(code=code, message=message, line=line, column=column))

    def _validate_element(self, element: CodeElement) -> None:
        """
        check one element's docstring

        arguments:
            `element: CodeElement`
                element to validate
        """
        module_docstrings = self.config.module_docstrings if self.config is not None else True
        if element.element_type == "module" and not module_docstrings:
            return

        if element.docstring is None:
            if self.should_have_docstring(element):
                self._report(
                    ErrorCode.MISSING_DOCSTRING,
                    f"missing docstring for {element.element_type} '{element.name}'",
                    element.line_number,
                )
            return

        if not element.docstring.strip():
            self._report(
                ErrorCode.NOT_AN_MDF_DOCSTRING,
                f"docstring for '{element.name}' is empty",
                element.line_number,
            )
            return

        parser = MDFParser()
        parsed = parser.parse(
            element.raw_docstring or element.docstring,
            element.docstring_start_line or element.line_number,
        )
        self._pending.extend(parser.diagnostics)

        if parsed.is_other_format:
            return

        self._check_summary_line(element)

        match element.element_type:
            case "function" | "method":
                self._validate_function(parsed, element)
            case "class":
                self._validate_class(parsed, element)
            case _:
                self._validate_outgoing(parsed, element)

    def _check_summary_line(self, element: CodeElement) -> None:
        """
        check that a multi-line docstring's preamble is on the configured line

        arguments:
            `element: CodeElement`
                element whose docstring to check
        """

        raw = element.raw_docstring
        if raw is None or len(raw.strip().splitlines()) < 2:
            return

        on_first_line = bool(raw.split("\n", 1)[0].strip())
        wanted = self.config.multi_line_summary_on_line if self.config is not None else 2
        line = element.docstring_start_line or element.line_number

        if wanted == 1 and not on_first_line:
            self._report(
                ErrorCode.MULTI_LINE_SUMMARY_FIRST_LINE,
                f"preamble of '{element.name}' should start right after the opening quotes",
                line,
            )
        elif wanted == 2 and on_first_line:
            self._report(
                ErrorCode.MULTI_LINE_SUMMARY_SECOND_LINE,
                f"preamble of '{element.name}' should start on the line after the opening quotes",
                line,
            )

    def _is_small(self, element: CodeElement) -> bool:
        limit = self.config.small_function_lines if self.config is not None else 0
        return (
            element.element_type in ("function", "method")
            and limit > 0
            and element.body_lines <= limit
        )

    def should_have_docstring(self, element: CodeElement) -> bool:
        """
        whether an element needs a docstring

        arguments:
            `element: CodeElement`
                element to check

        returns: `bool`
            true if the element should be documented
        """
        if element.element_type == "module":
            return True

        return not (element.is_private or element.optional_docstring or self._is_small(element))

    def _validate_function(self, parsed: ParsedDocstring, element: CodeElement) -> None:
        """
        check a function or method's docstring against its signature

        arguments:
            `parsed: ParsedDocstring`
                parsed docstring
            `element: CodeElement`
                function or method element
        """
        returns_something = returns_value(element)
        nothing_to_declare = (
            not element.arguments and not returns_something and not element.is_generator
        )
        # a small function or a property may have a preamble alone, but once a
        # docstring has a detail section, it has to have all of them
        preamble_only = not any(
            section.section_type in SECTION_ORDER for section in parsed.sections
        )
        sections_optional = nothing_to_declare or (
            preamble_only and (element.is_property or self._is_small(element))
        )

        self._validate_incoming(parsed, element, element.arguments, required=not sections_optional)
        self._validate_returns(parsed, element, returns_something, required=not sections_optional)

    def _validate_class(self, parsed: ParsedDocstring, element: CodeElement) -> None:
        """
        check a class's docstring against its body

        arguments:
            `parsed: ParsedDocstring`
                parsed docstring
            `element: CodeElement`
                class element
        """
        attributes_section = parsed.get_section(SectionType.ATTRIBUTES)

        if attributes_section is None:
            if element.attributes:
                self._report(
                    ErrorCode.MISSING_INCOMING_SECTION,
                    f"missing attributes section for class '{element.name}'",
                    element.line_number,
                )
        else:
            self._compare_declarations(
                attributes_section.items,
                required={name: (annotation, None) for name, annotation in element.attributes},
                known={
                    name: (annotation, None)
                    for name, annotation in element.known_attributes.items()
                },
                element=element,
                kind="attribute",
            )

        # some write the constructor's arguments in the class docstring
        arguments_section = parsed.get_first_section(
            frozenset({SectionType.ARGUMENTS, SectionType.PARAMETERS})
        )
        if arguments_section is not None:
            self._validate_incoming(parsed, element, element.init_arguments, required=False)

        self._validate_outgoing(parsed, element)

    def _validate_incoming(
        self,
        parsed: ParsedDocstring,
        element: CodeElement,
        arguments: list[tuple[str, str | None, str | None]],
        required: bool,
    ) -> None:
        """
        check an arguments or parameters section

        arguments:
            `parsed: ParsedDocstring`
                parsed docstring
            `element: CodeElement`
                element being validated
            `arguments: list[tuple[str, str | None, str | None]]`
                the arguments in the code
            `required: bool`
                whether a missing section should be reported
        """
        if element.element_type == "class":
            section = parsed.get_first_section(
                frozenset({SectionType.ARGUMENTS, SectionType.PARAMETERS})
            )
        else:
            section = parsed.get_first_section(INCOMING_SECTIONS)

        if section is None:
            if required and arguments:
                self._report(
                    ErrorCode.MISSING_INCOMING_SECTION,
                    f"missing arguments section for '{element.name}'",
                    element.line_number,
                )
            return

        declared = {name: (annotation, default) for name, annotation, default in arguments}
        self._compare_declarations(section.items, declared, declared, element, kind="argument")

    def _compare_declarations(
        self,
        items: list[SectionItem],
        required: dict[str, tuple[str | None, str | None]],
        known: dict[str, tuple[str | None, str | None]],
        element: CodeElement,
        kind: str,
    ) -> None:
        """
        compare documented declarations against the code

        names match with or without their `*`/`**` prefix

        arguments:
            `items: list[SectionItem]`
                the section's parsed items
            `required: dict[str, tuple[str | None, str | None]]`
                name to (annotation, default) of what must be documented
            `known: dict[str, tuple[str | None, str | None]]`
                name to (annotation, default) of what may be documented
            `element: CodeElement`
                element being validated
            `kind: str`
                "argument" or "attribute", for messages and codes
        """
        is_attribute = kind == "attribute"
        extra_code = (
            ErrorCode.EXTRA_CLASS_ATTRIBUTE_DECLARATION
            if is_attribute
            else ErrorCode.EXTRA_FUNCTION_ARGUMENT_DECLARATION
        )
        missing_code = (
            ErrorCode.MISSING_CLASS_ATTRIBUTE_DECLARATION
            if is_attribute
            else ErrorCode.MISSING_FUNCTION_ARGUMENT_DECLARATION
        )
        outdated_code = (
            ErrorCode.OUTDATED_CLASS_ATTRIBUTE_DECLARATION
            if is_attribute
            else ErrorCode.OUTDATED_FUNCTION_ARGUMENT_DECLARATION
        )

        article = "an" if is_attribute else "a"
        known_by_bare = {name.lstrip("*"): value for name, value in known.items()}
        documented: set[str] = set()

        for item in items:
            if not isinstance(item, ParameterDoc):
                continue

            bare = item.name.lstrip("*")
            documented.add(bare)
            line = item.location.line if item.location else element.line_number

            if bare not in known_by_bare:
                self._report(
                    extra_code,
                    f"'{item.name}' is not {article} {kind} of '{element.name}'",
                    line,
                )
                continue

            annotation, default = known_by_bare[bare]
            if annotation and not item.type_annotation:
                self._report(
                    outdated_code,
                    f"'{bare}' is `{annotation}` in the code, but is documented without a type",
                    line,
                )
            if (
                item.type_annotation
                and annotation
                and not _same_annotation(item.type_annotation, annotation)
            ):
                self._report(
                    outdated_code,
                    f"'{bare}' is documented as `{item.type_annotation}`, "
                    + f"but is `{annotation}` in the code",
                    line,
                )
            if item.default_value and default and not _same_value(item.default_value, default):
                self._report(
                    outdated_code,
                    f"'{bare}' is documented with default `{item.default_value}`, "
                    + f"but it is `{default}` in the code",
                    line,
                )

        for name in required:
            if name.lstrip("*") not in documented:
                self._report(
                    missing_code, f"{kind} '{name}' is not documented", element.line_number
                )

    def _validate_returns(
        self,
        parsed: ParsedDocstring,
        element: CodeElement,
        returns_something: bool,
        required: bool,
    ) -> None:
        """
        check yields and returns sections against the return annotation

        arguments:
            `parsed: ParsedDocstring`
                parsed docstring
            `element: CodeElement`
                function or method element
            `returns_something: bool`
                whether the function returns a value other than None
            `required: bool`
                whether a missing section should be reported
        """
        returns = parsed.get_section(SectionType.RETURNS)
        yields = parsed.get_section(SectionType.YIELDS)
        annotation = element.return_annotation

        if element.is_generator:
            if yields is None and returns is None and required:
                self._report(
                    ErrorCode.MISSING_RETURNS_SECTION,
                    f"missing yields section for generator '{element.name}'",
                    element.line_number,
                )
        elif yields is not None and yields.location is not None:
            self._report(
                ErrorCode.EXTRA_RETURN_TYPE_ANNOTATION,
                f"'{element.name}' has a yields section, but does not yield",
                yields.location.line,
            )
        elif returns is None and returns_something and required:
            self._report(
                ErrorCode.MISSING_RETURNS_SECTION,
                f"missing returns section for '{element.name}'",
                element.line_number,
            )

        if annotation is None:
            return

        if returns is not None:
            self._compare_types(returns.items, annotation, element, "return")

        yielded = _yield_annotation(annotation)
        if yields is not None and yielded is not None:
            self._compare_types(yields.items, yielded, element, "yield")

    def _compare_types(
        self,
        items: list[SectionItem],
        annotation: str,
        element: CodeElement,
        kind: str,
    ) -> None:
        """
        compare documented return or yield types against an annotation

        arguments:
            `items: list[SectionItem]`
                the section's parsed items
            `annotation: str`
                the annotation in the code
            `element: CodeElement`
                element being validated
            `kind: str`
                "return" or "yield", for messages
        """
        documented = [
            item for item in items if isinstance(item, ReturnDoc) and item.type_annotation
        ]
        if not documented:
            return

        documented_parts: set[str] = set()
        for item in documented:
            parts = _union_parts(item.type_annotation)
            if parts is None:
                return
            documented_parts |= parts

        actual_parts = _union_parts(annotation)
        if actual_parts is not None and frozenset(documented_parts) != actual_parts:
            written = " | ".join(item.type_annotation for item in documented)
            line = documented[0].location.line if documented[0].location else element.line_number
            self._report(
                ErrorCode.OUTDATED_RETURN_TYPE_ANNOTATION,
                f"{kind} type is documented as `{written}`, but is `{annotation}` in the code",
                line,
            )

    def _validate_outgoing(self, parsed: ParsedDocstring, element: CodeElement) -> None:
        """
        check a methods or functions section against the code

        everything listed has to exist, and every public method or function
        has to be listed

        arguments:
            `parsed: ParsedDocstring`
                parsed docstring
            `element: CodeElement`
                class or module element
        """
        section = parsed.get_first_section(OUTGOING_SECTIONS)
        if section is None:
            return

        kind = "method" if element.element_type == "class" else "function"
        for item in section.items:
            if not isinstance(item, FunctionDoc) or not item.name:
                continue
            if item.name not in element.outgoing_names:
                self._report(
                    ErrorCode.EXTRA_FUNCTION_DECLARATION,
                    f"'{item.name}' is not a {kind} of '{element.name}'",
                    item.location.line if item.location else element.line_number,
                )

        listed = {item.name for item in section.items if isinstance(item, FunctionDoc)}
        for name in sorted(element.required_outgoing - listed):
            self._report(
                ErrorCode.MISSING_FUNCTION_DECLARATION,
                f"public {kind} '{name}' is not listed under {section.header or 'its section'}",
                section.location.line if section.location else element.line_number,
            )
