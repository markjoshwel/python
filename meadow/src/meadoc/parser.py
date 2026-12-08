"""
the meadow Docstring Format parser

with all my heart, 2025-2026, mark joshwel <mark@joshwel.co>
SPDX-License-Identifier: 0BSD

the parser goes by indentation: a section header is only one at the
docstring's own indentation, a declaration only one at its section's item
indentation, and anything further in is a description
"""

import ast
import difflib
import re
from dataclasses import dataclass, field
from enum import Enum, auto

from meadoc.errors import DiagnosticCollection, ErrorCode, Location


class SectionType(Enum):
    """
    the kinds of section an MDF docstring can have

    attributes:
        `PREAMBLE: SectionType`
            initial description line (always first)
        `BODY: SectionType`
            additional description text
        `ATTRIBUTES: SectionType`
            class attributes
        `ARGUMENTS: SectionType`
            function arguments
        `PARAMETERS: SectionType`
            alternative name for arguments
        `FUNCTIONS: SectionType`
            module-level functions
        `METHODS: SectionType`
            class methods
        `RAISES: SectionType`
            exception classes
        `YIELDS: SectionType`
            values yielded by a generator
        `RETURNS: SectionType`
            return type annotation
        `USAGE: SectionType`
            usage examples
        `UNKNOWN: SectionType`
            unrecognised section
    """

    PREAMBLE = auto()
    BODY = auto()
    ATTRIBUTES = auto()
    ARGUMENTS = auto()
    PARAMETERS = auto()
    FUNCTIONS = auto()
    METHODS = auto()
    RAISES = auto()
    YIELDS = auto()
    RETURNS = auto()
    USAGE = auto()
    UNKNOWN = auto()


# section names (without the trailing colon) that trigger MDF parsing
SECTION_NAMES: dict[str, SectionType] = {
    "attributes": SectionType.ATTRIBUTES,
    "arguments": SectionType.ARGUMENTS,
    "parameters": SectionType.PARAMETERS,
    "functions": SectionType.FUNCTIONS,
    "methods": SectionType.METHODS,
    "raises": SectionType.RAISES,
    "yields": SectionType.YIELDS,
    "returns": SectionType.RETURNS,
    "usage": SectionType.USAGE,
    # either is fine, so neither is a misspelling of the other
    "example": SectionType.USAGE,
    "examples": SectionType.USAGE,
}

# kept for backwards compatibility with older callers
SECTION_HEADERS: dict[str, SectionType] = {
    f"{name}:": section_type for name, section_type in SECTION_NAMES.items()
}

INCOMING_SECTIONS: frozenset[SectionType] = frozenset(
    {SectionType.ATTRIBUTES, SectionType.ARGUMENTS, SectionType.PARAMETERS}
)
OUTGOING_SECTIONS: frozenset[SectionType] = frozenset({SectionType.FUNCTIONS, SectionType.METHODS})

# sections that may carry a single item on the header line itself,
# e.g. "returns: `int`"
INLINE_SECTIONS: frozenset[SectionType] = frozenset(
    {SectionType.RAISES, SectionType.YIELDS, SectionType.RETURNS}
)

# order of the detail sections; returns is always the last of them.
# preamble, body and usage are free-standing and are not ordered.
SECTION_ORDER: dict[SectionType, int] = {
    SectionType.ATTRIBUTES: 1,
    SectionType.ARGUMENTS: 1,
    SectionType.PARAMETERS: 1,
    SectionType.FUNCTIONS: 2,
    SectionType.METHODS: 2,
    SectionType.RAISES: 3,
    SectionType.YIELDS: 4,
    SectionType.RETURNS: 5,
}

# common misspellings or other-format spellings of section names
SECTION_ALIASES: dict[str, str] = {
    "argument": "arguments",
    "args": "arguments",
    "arg": "arguments",
    "params": "parameters",
    "param": "parameters",
    "parameter": "parameters",
    "attribute": "attributes",
    "attrs": "attributes",
    "attr": "attributes",
    "function": "functions",
    "method": "methods",
    "raise": "raises",
    "throws": "raises",
    "exceptions": "raises",
    "yield": "yields",
    "return": "returns",
}

_HEADER_PATTERN = re.compile(r"^([A-Za-z][A-Za-z ]*?)\s*:(?:\s+(.*))?$")
_LONE_WORD_PATTERN = re.compile(r"^([A-Za-z]+)(:?)$")
_FUNCTION_NAME_PATTERN = re.compile(r"^(?:async\s+)?def\s+([A-Za-z_]\w*)")
_DOTTED_NAME_PATTERN = re.compile(r"^[A-Za-z_][\w]*(\.[A-Za-z_][\w]*)*$")


@dataclass
class ParameterDoc:
    """
    one declared attribute, argument or parameter

    attributes:
        `name: str`
            parameter name, including any leading `*` or `**`
        `type_annotation: str`
            type annotation (may be empty)
        `default_value: str | None`
            default value if any
        `description: list[str]`
            description lines
        `location: Location | None`
            source location
    """

    name: str
    type_annotation: str
    default_value: str | None
    description: list[str] = field(default_factory=list)
    location: Location | None = None


@dataclass
class FunctionDoc:
    """
    one listed function or method

    attributes:
        `signature: str`
            function signature text
        `description: list[str]`
            description lines
        `location: Location | None`
            source location
        `name: str`
            function name extracted from the signature, empty if unparseable
    """

    signature: str
    description: list[str] = field(default_factory=list)
    location: Location | None = None
    name: str = ""


@dataclass
class ExceptionDoc:
    """
    one listed exception

    attributes:
        `exception_class: str`
            exception class name
        `description: list[str]`
            description lines
        `location: Location | None`
            source location
    """

    exception_class: str
    description: list[str] = field(default_factory=list)
    location: Location | None = None


@dataclass
class ReturnDoc:
    """
    one listed return or yield type

    attributes:
        `type_annotation: str`
            return type annotation
        `description: list[str]`
            description lines
        `location: Location | None`
            source location
    """

    type_annotation: str
    description: list[str] = field(default_factory=list)
    location: Location | None = None


SectionItem = ParameterDoc | FunctionDoc | ExceptionDoc | ReturnDoc


@dataclass
class Section:
    """
    one section of an MDF docstring

    attributes:
        `section_type: SectionType`
            type of section
        `content: list[str]`
            raw content lines, dedented to the docstring's base indentation,
            including the header line
        `items: list[ParameterDoc | FunctionDoc | ExceptionDoc | ReturnDoc]`
            parsed items within section
        `location: Location | None`
            source location
        `header: str`
            the header name as written, e.g. "arguments" or "examples"
    """

    section_type: SectionType
    content: list[str] = field(default_factory=list)
    items: list[ParameterDoc | FunctionDoc | ExceptionDoc | ReturnDoc] = field(default_factory=list)
    location: Location | None = None
    header: str = ""


@dataclass
class ParsedDocstring:
    """
    an MDF docstring, parsed

    attributes:
        `preamble: str`
            first line description
        `body: list[str]`
            body text lines between the preamble and the first section
        `sections: list[Section]`
            parsed sections
        `raw_text: str`
            original docstring text
        `is_mdf: bool`
            whether the docstring has at least one MDF section
        `diagnostics: DiagnosticCollection`
            parsing diagnostics
        `postamble: list[str]`
            body text lines that come after a section
        `is_other_format: bool`
            whether the docstring looks like a sphinx or google docstring
    """

    preamble: str = ""
    body: list[str] = field(default_factory=list)
    sections: list[Section] = field(default_factory=list)
    raw_text: str = ""
    is_mdf: bool = False
    diagnostics: DiagnosticCollection = field(default_factory=DiagnosticCollection)
    postamble: list[str] = field(default_factory=list)
    is_other_format: bool = False

    def get_section(self, section_type: SectionType) -> Section | None:
        """
        the first section of a type

        arguments:
            `section_type: SectionType`
                the section type to find

        returns: `Section | None`
            the section if found, None otherwise
        """
        for section in self.sections:
            if section.section_type == section_type:
                return section
        return None

    def get_first_section(self, section_types: frozenset[SectionType]) -> Section | None:
        """
        the first section whose type is in a set of types

        arguments:
            `section_types: frozenset[SectionType]`
                the section types to look for

        returns: `Section | None`
            the first matching section if found, None otherwise
        """
        for section in self.sections:
            if section.section_type in section_types:
                return section
        return None

    def has_section(self, section_type: SectionType) -> bool:
        """
        whether there's a section of a type

        arguments:
            `section_type: SectionType`
                the section type to check

        returns: `bool`
            true if section exists
        """
        return any(s.section_type == section_type for s in self.sections)


@dataclass
class _Line:
    """
    one docstring line with its position

    attributes:
        `text: str`
            line text, dedented to the docstring's base indentation
        `line: int`
            1-indexed line number in the source file
        `column: int`
            0-indexed column of the first non-whitespace character in the source
    """

    text: str
    line: int
    column: int

    @property
    def stripped(self) -> str:
        """
        the line without surrounding whitespace

        returns: `str`
            stripped text
        """
        return self.text.strip()

    @property
    def indent(self) -> int:
        """
        indentation of the dedented line

        returns: `int`
            number of leading whitespace characters
        """
        return len(self.text) - len(self.text.lstrip())


def _strip_code_blocks(text: str) -> str:
    """
    remove fenced code blocks from text

    arguments:
        `text: str`
            text to strip

    returns: `str`
        text with the contents of ``` fenced blocks removed
    """
    kept: list[str] = []
    in_block = False
    for line in text.split("\n"):
        if line.strip().startswith("```"):
            in_block = not in_block
            continue
        if not in_block:
            kept.append(line)
    return "\n".join(kept)


def _split_top_level(text: str, separator: str) -> int:
    """
    the first top-level occurrence of a single-character separator

    top-level means outside brackets and string literals. for "=", comparisons
    like "==", "<=", ">=" and "!=" are skipped

    arguments:
        `text: str`
            text to search
        `separator: str`
            single character to find

    returns: `int`
        index of the separator, or -1 if not found
    """
    depth = 0
    quote: str | None = None
    i = 0
    while i < len(text):
        char = text[i]
        if quote is not None:
            if char == "\\":
                i += 2
                continue
            if char == quote:
                quote = None
        elif char in "\"'":
            quote = char
        elif char in "([{":
            depth += 1
        elif char in ")]}":
            depth -= 1
        elif char == separator and depth == 0:
            if separator != "=":
                return i
            previous = text[i - 1] if i > 0 else ""
            following = text[i + 1] if i + 1 < len(text) else ""
            if previous not in "=<>!" and following != "=":
                return i
        i += 1
    return -1


def parse_declaration(declaration: str) -> tuple[str, str, str | None]:
    """
    split a declaration like `name: str = "default"` into its parts

    arguments:
        `declaration: str`
            declaration string without backticks

    returns: `tuple[str, str, str | None]`
        (name, type_annotation, default_value)
    """
    declaration = " ".join(declaration.split())

    colon = _split_top_level(declaration, ":")
    if colon == -1:
        equals = _split_top_level(declaration, "=")
        if equals == -1:
            return declaration.strip(), "", None
        return declaration[:equals].strip(), "", declaration[equals + 1 :].strip()

    name = declaration[:colon].strip()
    rest = declaration[colon + 1 :]
    equals = _split_top_level(rest, "=")
    if equals == -1:
        return name, rest.strip(), None
    return name, rest[:equals].strip(), rest[equals + 1 :].strip()


def is_valid_annotation(annotation: str) -> bool:
    """
    whether a type annotation is valid python

    arguments:
        `annotation: str`
            the annotation text

    returns: `bool`
        true if the annotation parses as a python expression
    """
    try:
        _ = ast.parse(annotation, mode="eval")
    except (SyntaxError, ValueError):  # ValueError: null bytes, before 3.12
        return False
    return True


class MDFParser:
    """
    parser for the meadow Docstring Format, noting any issues as it goes

    attributes:
        `file_path: str | None`
            path to source file for location tracking
        `diagnostics: DiagnosticCollection`
            collection of parsing diagnostics

    usage:
        ```python
        parser = MDFParser("src/main.py")
        result = parser.parse(docstring, line_offset=10)

        if result.is_mdf:
            print(result.preamble)
            for section in result.sections:
                print(section.section_type)
        ```
    """

    file_path: str | None
    diagnostics: DiagnosticCollection

    def __init__(self, file_path: str | None = None) -> None:
        """
        a parser for docstrings from one file

        arguments:
            `file_path: str | None = None`
                path to source file for location tracking
        """
        self.file_path = file_path
        self.diagnostics = DiagnosticCollection()

    def parse(self, docstring: str, line_offset: int = 1) -> ParsedDocstring:
        """
        parse a docstring

        for line numbers to be right, pass the raw docstring (the string literal's
        value, not what `ast.get_docstring` cleans up) and the line it starts on

        arguments:
            `docstring: str`
                the docstring to parse
            `line_offset: int = 1`
                line number of the docstring's first line in the source file

        returns: `ParsedDocstring`
            parsed docstring with diagnostics
        """
        result = ParsedDocstring(raw_text=docstring)
        self.diagnostics = DiagnosticCollection()

        if not docstring.strip():
            return result

        if self._looks_like_other_format(docstring):
            result.is_other_format = True
            self.diagnostics.add_error(
                ErrorCode.OTHER_FORMAT_DOCSTRING,
                "docstring appears to be in another format (sphinx/google style)",
                line_offset,
            )
            result.diagnostics = self.diagnostics
            return result

        lines = self._dedent(docstring, line_offset)
        self._split_sections(lines, result)

        for section in result.sections:
            self._parse_section_content(section, lines)

        self._validate_section_order(result)
        self._validate_duplicate_sections(result)

        result.diagnostics = self.diagnostics
        return result

    def _dedent(self, docstring: str, line_offset: int) -> list[_Line]:
        """
        split a docstring into lines, without their common indentation

        the first line is handled on its own, as it follows the opening quotes and
        has no indentation of its own

        arguments:
            `docstring: str`
                the docstring to split
            `line_offset: int`
                line number of the first line

        returns: `list[_Line]`
            dedented lines with source positions
        """
        # split on "\n" only: str.splitlines would also split on form feeds,
        # which fastapi users put in docstrings to cut route descriptions
        raw_lines = docstring.expandtabs().split("\n")
        indents = [len(line) - len(line.lstrip()) for line in raw_lines[1:] if line.strip()]
        common = min(indents) if indents else 0

        lines: list[_Line] = []
        for i, raw in enumerate(raw_lines):
            column = len(raw) - len(raw.lstrip())
            text = raw.strip() if i == 0 else raw[common:].rstrip()
            lines.append(_Line(text=text, line=line_offset + i, column=column))
        return lines

    def _split_sections(self, lines: list[_Line], result: ParsedDocstring) -> None:
        """
        split dedented lines into preamble, body, sections and postamble

        arguments:
            `lines: list[_Line]`
                dedented docstring lines
            `result: ParsedDocstring`
                result to fill in
        """
        current: Section | None = None
        in_code_block = False
        seen_preamble = False
        seen_section = False

        for index, line in enumerate(lines):
            stripped = line.stripped

            # the preamble is the first non-blank line, unless that is a section
            if not seen_preamble:
                if not stripped or stripped == "\f":
                    continue
                seen_preamble = True
                if self._header(line) is None:
                    result.preamble = stripped
                    continue
                self.diagnostics.add_error(
                    ErrorCode.MISSING_PREAMBLE,
                    "MDF docstring missing preamble",
                    line.line,
                    line.column,
                )

            if stripped.startswith("```"):
                in_code_block = not in_code_block

            header = None if in_code_block or line.indent > 0 else self._header(line)
            if header is not None:
                section_type, name = header
                current = Section(
                    section_type=section_type,
                    location=Location(line.line, line.column, self.file_path),
                    header=name,
                )
                current.content.append(line.text)
                result.sections.append(current)
                result.is_mdf = True
                seen_section = True
                continue

            if current is not None and (not stripped or line.indent > 0 or in_code_block):
                current.content.append(line.text)
                continue

            if stripped.startswith("```") and current is not None and not in_code_block:
                # closing fence of a block that lives in the section
                current.content.append(line.text)
                continue

            # base-level text ends the current section
            current = None
            if line.indent == 0 and not in_code_block and stripped:
                self._check_near_miss_header(line, lines[index + 1 :])
            (result.postamble if seen_section else result.body).append(line.text)

        # drop blank lines at the edges of free text
        result.body = _trim_blank(result.body)
        result.postamble = _trim_blank(result.postamble)

    def _header(self, line: _Line) -> tuple[SectionType, str] | None:
        """
        the section a base-level line is the header of, if any

        arguments:
            `line: _Line`
                line to check

        returns: `tuple[SectionType, str] | None`
            the section type and the name as written, or None
        """
        match = _HEADER_PATTERN.match(line.stripped)
        if match is None:
            return None

        name = match.group(1)
        section_type = SECTION_NAMES.get(name.lower())
        if section_type is None:
            return None

        rest = (match.group(2) or "").strip()
        if not rest:
            return section_type, name

        # only returns/raises/yields may carry an item on the header line
        if section_type not in INLINE_SECTIONS:
            return None

        if not rest.startswith("`"):
            self.diagnostics.add_error(
                ErrorCode.MISSING_BACKTICKS,
                f"'{name}:' type should be wrapped in backticks",
                line.line,
                line.column,
            )
        return section_type, name

    def _check_near_miss_header(self, line: _Line, following: list[_Line]) -> None:
        """
        note a line that looks like a misspelled or colon-less header

        arguments:
            `line: _Line`
                base-level line to check
            `following: list[_Line]`
                lines after it, used to see if an indented block follows
        """
        match = _LONE_WORD_PATTERN.match(line.stripped)
        if match is None:
            return

        word, colon = match.group(1).lower(), match.group(2)
        next_line = next((candidate for candidate in following if candidate.stripped), None)
        followed_by_block = next_line is not None and next_line.indent > 0

        if not colon:
            if word in SECTION_NAMES and followed_by_block:
                self.diagnostics.add_error(
                    ErrorCode.MISSING_SECTION_COLON,
                    f"section header '{match.group(1)}' is missing its colon",
                    line.line,
                    line.column,
                )
            return

        suggestion = SECTION_ALIASES.get(word)
        if suggestion is None:
            close = difflib.get_close_matches(word, list(SECTION_NAMES), n=1, cutoff=0.8)
            suggestion = close[0] if close else None
        if suggestion is not None:
            self.diagnostics.add_error(
                ErrorCode.MISSPELLED_SECTION_NAME,
                f"unknown section '{match.group(1)}:', did you mean '{suggestion}:'?",
                line.line,
                line.column,
            )

    def _looks_like_other_format(self, docstring: str) -> bool:
        """
        whether a docstring looks like sphinx or google style

        arguments:
            `docstring: str`
                docstring to check

        returns: `bool`
            true if appears to be another format
        """
        text = _strip_code_blocks(docstring)

        sphinx_patterns = [
            r":param\s+[\w*]+:",
            r":returns?:",
            r":raises?\s*[\w.]*:",
            r":type\s+\w+:",
            r":rtype:",
        ]
        google_patterns = [
            r"^\s*Args:\s*$",
            r"^\s*Returns:\s*$",
            r"^\s*Raises:\s*$",
            r"^\s*Yields:\s*$",
            r"^\s*Examples:\s*$",
        ]
        return any(
            re.search(pattern, text, re.MULTILINE)
            for pattern in (*sphinx_patterns, *google_patterns)
        )

    def _parse_section_content(self, section: Section, lines: list[_Line]) -> None:
        """
        parse the items of a section

        arguments:
            `section: Section`
                section to parse
            `lines: list[_Line]`
                all dedented docstring lines, for positions
        """
        if section.section_type in (SectionType.USAGE, SectionType.UNKNOWN):
            return

        start_line = section.location.line if section.location else 0
        body = [line for line in lines if line.line > start_line][: len(section.content) - 1]

        header_item = self._inline_item(section, lines)
        if header_item is not None:
            # with an item on the header line, everything below describes it
            header_item.description.extend(line.stripped for line in body if line.stripped)
            section.items.append(header_item)
            return

        section.items.extend(self._parse_items(section, body))
        self._check_duplicates(section)

    def _inline_item(self, section: Section, lines: list[_Line]) -> SectionItem | None:
        """
        the item on a header line, like "returns: `int`"

        arguments:
            `section: Section`
                section whose header to read
            `lines: list[_Line]`
                all dedented docstring lines

        returns: `SectionItem | None`
            the item, or None if the header line carries nothing
        """
        if section.section_type not in INLINE_SECTIONS or section.location is None:
            return None

        header_line = next((line for line in lines if line.line == section.location.line), None)
        if header_line is None:
            return None

        _, _, rest = header_line.stripped.partition(":")
        rest = rest.strip()
        if not rest:
            return None

        location = Location(header_line.line, header_line.column, self.file_path)
        if not rest.startswith("`"):
            # already reported as missing backticks when the header was read
            return self._make_item(section, "", rest, location, check=False)

        declaration, description = _split_backticked(rest)
        return self._make_item(section, declaration, description, location)

    def _parse_items(self, section: Section, body: list[_Line]) -> list[SectionItem]:
        """
        parse the items under a section's header

        arguments:
            `section: Section`
                section being parsed
            `body: list[_Line]`
                the section's lines below its header

        returns: `list[SectionItem]`
            parsed items
        """
        items: list[SectionItem] = []
        item_indent: int | None = None
        current: SectionItem | None = None
        in_code_block = False
        index = 0

        while index < len(body):
            line = body[index]
            stripped = line.stripped
            index += 1

            if not stripped:
                continue

            if item_indent is None:
                item_indent = line.indent

            fence = stripped.startswith("```")
            if in_code_block or (fence and current is not None and line.indent > item_indent):
                if fence:
                    in_code_block = not in_code_block
                if current is not None:
                    current.description.append(stripped)
                continue

            if line.indent > item_indent:
                if current is None:
                    self.diagnostics.add_error(
                        ErrorCode.INVALID_INDENTATION,
                        "description is indented, but there is no declaration above it",
                        line.line,
                        line.column,
                    )
                    continue
                current.description.append(stripped)
                continue

            if line.indent < item_indent:
                self.diagnostics.add_error(
                    ErrorCode.INVALID_INDENTATION,
                    f"line is less indented than the other '{section.header}:' entries",
                    line.line,
                    line.column,
                )

            # a new declaration
            location = Location(line.line, line.column, self.file_path)
            if stripped.startswith("`"):
                text = stripped
                # multi-line declaration: read until the closing backtick
                while "`" not in text[1:] and index < len(body):
                    text = f"{text} {body[index].stripped}"
                    index += 1
                declaration, description = _split_backticked(text)
            else:
                self.diagnostics.add_error(
                    ErrorCode.MISSING_BACKTICKS,
                    f"'{section.header}:' entries should be wrapped in backticks",
                    line.line,
                    line.column,
                )
                declaration, description = stripped, ""

            current = self._make_item(
                section,
                declaration,
                description,
                location,
                check=stripped.startswith("`"),
            )
            items.append(current)

        return items

    def _make_item(
        self,
        section: Section,
        declaration: str,
        description: str,
        location: Location,
        check: bool = True,
    ) -> SectionItem:
        """
        build a section item from its declaration text

        arguments:
            `section: Section`
                section the item belongs to
            `declaration: str`
                text inside the backticks
            `description: str`
                any text after the closing backtick on the same line
            `location: Location`
                where the declaration is
            `check: bool = True`
                whether to report an invalid declaration; off when the line
                was already reported for missing backticks

        returns: `SectionItem`
            the parsed item
        """
        descriptions = [description] if description else []

        if section.section_type in INCOMING_SECTIONS:
            name, type_annotation, default = parse_declaration(declaration)
            invalid_code = (
                ErrorCode.INVALID_CLASS_ATTRIBUTE_DECLARATION
                if section.section_type == SectionType.ATTRIBUTES
                else ErrorCode.INVALID_FUNCTION_ARGUMENT_DECLARATION
            )
            if not check:
                pass
            elif not name.lstrip("*").isidentifier():
                self.diagnostics.add_error(
                    invalid_code,
                    f"'{name}' is not a valid name",
                    location.line,
                    location.column,
                )
            elif type_annotation and not is_valid_annotation(type_annotation):
                self.diagnostics.add_error(
                    invalid_code,
                    f"type of '{name}' is not a valid annotation: {type_annotation}",
                    location.line,
                    location.column,
                )
            return ParameterDoc(
                name=name,
                type_annotation=type_annotation,
                default_value=default,
                description=descriptions,
                location=location,
            )

        if section.section_type in OUTGOING_SECTIONS:
            signature = " ".join(declaration.split())
            match = _FUNCTION_NAME_PATTERN.match(signature)
            if match is None and check:
                self.diagnostics.add_error(
                    ErrorCode.INVALID_FUNCTION_DECLARATION,
                    f"'{signature}' should look like `def name()`",
                    location.line,
                    location.column,
                )
            return FunctionDoc(
                signature=signature,
                description=descriptions,
                location=location,
                name=match.group(1) if match else "",
            )

        if section.section_type == SectionType.RAISES:
            exception_class = declaration.strip()
            if check and not _DOTTED_NAME_PATTERN.match(exception_class):
                self.diagnostics.add_error(
                    ErrorCode.UNKNOWN_RAISES_CLASS,
                    f"'{exception_class}' is not an exception class name",
                    location.line,
                    location.column,
                )
            return ExceptionDoc(
                exception_class=exception_class,
                description=descriptions,
                location=location,
            )

        type_annotation = declaration.strip()
        if check and not is_valid_annotation(type_annotation):
            self.diagnostics.add_error(
                ErrorCode.INVALID_RETURN_TYPE_ANNOTATION,
                f"'{type_annotation}' is not a valid annotation",
                location.line,
                location.column,
            )
        return ReturnDoc(
            type_annotation=type_annotation,
            description=descriptions,
            location=location,
        )

    def _check_duplicates(self, section: Section) -> None:
        """
        note items declared twice in one section

        arguments:
            `section: Section`
                section to check
        """
        seen: set[str] = set()
        for item in section.items:
            if isinstance(item, ParameterDoc):
                key = item.name.lstrip("*")
                code = (
                    ErrorCode.DUPLICATE_CLASS_ATTRIBUTE_DECLARATION
                    if section.section_type == SectionType.ATTRIBUTES
                    else ErrorCode.DUPLICATE_FUNCTION_ARGUMENT_DECLARATION
                )
            elif isinstance(item, FunctionDoc):
                key, code = item.name, ErrorCode.DUPLICATE_FUNCTION_DECLARATION
            elif isinstance(item, ExceptionDoc):
                key, code = item.exception_class, ErrorCode.DUPLICATE_RAISES_CLASS
            else:
                key, code = item.type_annotation, ErrorCode.DUPLICATE_RETURN_TYPE_ANNOTATION

            if not key:
                continue
            if key in seen and item.location is not None:
                self.diagnostics.add_error(
                    code,
                    f"'{key}' is declared more than once in '{section.header}:'",
                    item.location.line,
                    item.location.column,
                )
            seen.add(key)

    def _validate_section_order(self, parsed: ParsedDocstring) -> None:
        """
        note details that are out of order

        the order is incoming, outgoing, raises, yields, returns. body text and usage
        may go anywhere

        arguments:
            `parsed: ParsedDocstring`
                parsed docstring to validate
        """
        last_order = 0
        last_name = ""
        for section in parsed.sections:
            order = SECTION_ORDER.get(section.section_type)
            if order is None:
                continue
            if order < last_order and section.location is not None:
                self.diagnostics.add_error(
                    ErrorCode.SECTIONS_OUT_OF_ORDER,
                    f"'{section.header}:' should come before '{last_name}:'",
                    section.location.line,
                    section.location.column,
                )
            if order >= last_order:
                last_order = order
                last_name = section.header

    def _validate_duplicate_sections(self, parsed: ParsedDocstring) -> None:
        """
        note a detail section that appears twice

        arguments:
            `parsed: ParsedDocstring`
                parsed docstring to validate
        """
        seen: dict[int, str] = {}
        for section in parsed.sections:
            order = SECTION_ORDER.get(section.section_type)
            if order is None or section.location is None:
                continue
            if order in seen:
                self.diagnostics.add_error(
                    ErrorCode.MALFORMED_MDF_DOCSTRING,
                    f"'{section.header}:' repeats an earlier '{seen[order]}:' section",
                    section.location.line,
                    section.location.column,
                )
            else:
                seen[order] = section.header


def _split_backticked(text: str) -> tuple[str, str]:
    """
    split "`declaration` description" into its two parts

    arguments:
        `text: str`
            text starting with a backtick

    returns: `tuple[str, str]`
        (declaration without backticks, trailing description)
    """
    if not text.startswith("`"):
        return text.strip(), ""
    end = text.find("`", 1)
    if end == -1:
        return text[1:].strip(), ""
    return text[1:end].strip(), text[end + 1 :].strip()


def _trim_blank(lines: list[str]) -> list[str]:
    """
    lines without the blank ones at the start and end

    arguments:
        `lines: list[str]`
            lines to trim

    returns: `list[str]`
        trimmed lines
    """
    start = 0
    end = len(lines)
    while start < end and not lines[start].strip():
        start += 1
    while end > start and not lines[end - 1].strip():
        end -= 1
    return lines[start:end]


def parse_docstring(
    docstring: str, file_path: str | None = None, line_offset: int = 1
) -> ParsedDocstring:
    """
    parse a docstring, for when the issues aren't needed

    arguments:
        `docstring: str`
            the docstring to parse
        `file_path: str | None = None`
            path to source file
        `line_offset: int = 1`
            starting line number

    returns: `ParsedDocstring`
        parsed docstring structure
    """
    parser = MDFParser(file_path)
    return parser.parse(docstring, line_offset)
