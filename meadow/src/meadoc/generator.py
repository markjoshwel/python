"""
writing MDF docstrings into source files, for `meadoc format`

with all my heart, 2025-2026, mark joshwel <mark@joshwel.co>
SPDX-License-Identifier: 0BSD

missing docstrings are generated from the code, and outdated ones rebuilt,
keeping everything that was written by hand
"""

import re
from pathlib import Path
from typing import TypedDict

from .config import Config, line_ending_for
from .errors import ErrorCode
from .parser import (
    INCOMING_SECTIONS,
    OUTGOING_SECTIONS,
    ParameterDoc,
    ParsedDocstring,
    ReturnDoc,
    Section,
    SectionType,
    parse_docstring,
)
from .validator import CodeElement, MDFValidator, analyse_file, returns_value

DEFAULT_TODOC_MESSAGE = "# TODOC: meadoc"

# what --fix-malformed rebuilds: anything outdated, and sections out of order
# (a missing methods or functions entry is left to you, as meadoc doesn't write
# those)
FIXABLE_CODES = (ErrorCode.OUTDATED_MDF_DOCSTRING, ErrorCode.SECTIONS_OUT_OF_ORDER)
NOT_FIXABLE_CODES = (ErrorCode.MISSING_FUNCTION_DECLARATION,)

# what --fix-malformed fixes by moving the preamble, without a rebuild
SUMMARY_LINE_CODES = (
    ErrorCode.MULTI_LINE_SUMMARY_FIRST_LINE,
    ErrorCode.MULTI_LINE_SUMMARY_SECOND_LINE,
)

_OPENING_QUOTES = re.compile(r"^(\s*[rRuU]?(?:\"\"\"|\'\'\'))(.*)$")


class UpdateResult(TypedDict):
    """
    what updating a file's docstrings did

    attributes:
        `generated: int`
            number of new docstrings generated
        `updated: int`
            number of existing docstrings updated
        `skipped: int`
            number of docstrings that needed fixing but were left alone
        `malformed: int`
            number of docstrings with malformed syntax, which are never rewritten
    """

    generated: int
    updated: int
    skipped: int
    malformed: int


class DocstringBuilder:
    """
    builds MDF docstrings from code elements

    attributes:
        `config: Config`
            configuration, for indentation and where the preamble goes
        `todoc_message: str`
            placeholder text for anything that still needs writing

    usage:
        ```python
        builder = DocstringBuilder(config)

        # generate a new docstring
        docstring = builder.build(element)

        # rebuild an existing docstring, keeping what was written by hand
        docstring = builder.build(element, existing_docstring)
        ```
    """

    config: Config
    todoc_message: str

    def __init__(
        self,
        config: Config | None = None,
        todoc_message: str = DEFAULT_TODOC_MESSAGE,
    ) -> None:
        self.config = config or Config.default()
        self.todoc_message = todoc_message

    def build(self, element: CodeElement, existing_docstring: str | None = None) -> str:
        """
        an MDF docstring for a code element

        declarations come from the code. descriptions, body text, and the sections
        that can't be generated (methods, raises, usage) are kept from the existing
        docstring

        arguments:
            `element: CodeElement`
                code element to document
            `existing_docstring: str | None = None`
                existing docstring to keep written content from

        returns: `str`
            the docstring's content, without quotes
        """
        parsed = parse_docstring(existing_docstring) if existing_docstring else ParsedDocstring()
        indent = self.config.format.indent()

        lines: list[str] = [parsed.preamble or self._generate_preamble(element)]
        if parsed.body:
            lines.extend(["", *parsed.body])

        lines.extend(self._incoming_section(element, parsed, indent))

        for section_types in (OUTGOING_SECTIONS, frozenset({SectionType.RAISES})):
            lines.extend(_copy_sections(parsed, section_types))

        lines.extend(self._returns_sections(element, parsed, indent))
        lines.extend(_copy_sections(parsed, frozenset({SectionType.USAGE})))

        if parsed.postamble:
            lines.extend(["", *parsed.postamble])

        return self._format_docstring(lines)

    def _generate_preamble(self, element: CodeElement) -> str:
        name = element.name.split(".")[-1]
        match element.element_type:
            case "module":
                return f"module-level docstring for {name}"
            case "class":
                return f"a class representing {name}"
            case _:
                return f"{name} implementation"

    def _incoming_section(
        self,
        element: CodeElement,
        parsed: ParsedDocstring,
        indent: str,
    ) -> list[str]:
        """
        the arguments or attributes section, from the code

        arguments:
            `element: CodeElement`
                element to document
            `parsed: ParsedDocstring`
                existing docstring, for descriptions and the section's name
            `indent: str`
                one level of indentation

        returns: `list[str]`
            section lines, starting with a blank line, or nothing
        """
        declarations: list[tuple[str, str | None, str | None]]
        if element.element_type == "class":
            declarations = [(name, annotation, None) for name, annotation in element.attributes]
            header = "attributes"
        else:
            declarations = element.arguments
            header = "arguments"

        existing = parsed.get_first_section(INCOMING_SECTIONS)
        if existing is not None and element.element_type != "class":
            header = existing.header
        if not declarations:
            # keep a hand-written section even if there is nothing to declare
            return _copy_sections(parsed, INCOMING_SECTIONS)

        descriptions: dict[str, list[str]] = {}
        if existing is not None:
            for item in existing.items:
                if isinstance(item, ParameterDoc) and item.description:
                    descriptions[item.name.lstrip("*")] = item.description

        lines = ["", f"{header}:"]
        for name, annotation, default in declarations:
            declaration = f"{name}: {annotation or 'Any'}"
            if default is not None:
                declaration += f" = {default}"
            lines.append(f"{indent}`{declaration}`")
            for description in descriptions.get(name.lstrip("*"), [self.todoc_message]):
                lines.append(f"{indent * 2}{description}")

        return lines

    def _returns_sections(
        self,
        element: CodeElement,
        parsed: ParsedDocstring,
        indent: str,
    ) -> list[str]:
        """
        the yields and returns sections

        arguments:
            `element: CodeElement`
                element to document
            `parsed: ParsedDocstring`
                existing docstring, for descriptions
            `indent: str`
                one level of indentation

        returns: `list[str]`
            section lines, each section starting with a blank line
        """
        if element.element_type not in ("function", "method"):
            return []

        lines: list[str] = []
        if element.is_generator:
            lines.extend(_copy_sections(parsed, frozenset({SectionType.YIELDS})))
            lines.extend(_copy_sections(parsed, frozenset({SectionType.RETURNS})))
            if lines or not element.return_annotation:
                return lines
            # no yields section yet: document the iterator type as returned
            return ["", f"returns: `{element.return_annotation}`", f"{indent}{self.todoc_message}"]

        if not returns_value(element):
            return []

        description = [self.todoc_message]
        existing = parsed.get_section(SectionType.RETURNS)
        if existing is not None:
            written = [
                line
                for item in existing.items
                if isinstance(item, ReturnDoc)
                for line in item.description
            ]
            description = written or description

        lines = ["", f"returns: `{element.return_annotation}`"]
        lines.extend(f"{indent}{line}" for line in description)
        return lines

    def _format_docstring(self, lines: list[str]) -> str:
        content = "\n".join(lines)
        if self.config.multi_line_summary_on_line == 2 and len(lines) > 1:
            content = "\n" + content
        return content


def _copy_sections(parsed: ParsedDocstring, section_types: frozenset[SectionType]) -> list[str]:
    """
    copy existing sections verbatim

    arguments:
        `parsed: ParsedDocstring`
            existing docstring
        `section_types: frozenset[SectionType]`
            which sections to copy

    returns: `list[str]`
        the sections' lines, each section starting with a blank line
    """
    lines: list[str] = []
    for section in parsed.sections:
        if section.section_type in section_types:
            lines.extend(["", *_trimmed(section)])
    return lines


def _trimmed(section: Section) -> list[str]:
    content = list(section.content)
    while content and not content[-1].strip():
        _ = content.pop()
    return content


class DocstringUpdater:
    """
    adds missing docstrings to source files, and rebuilds outdated ones

    attributes:
        `config: Config`
            meadow configuration
        `builder: DocstringBuilder`
            builder for generating docstrings
        `validator: MDFValidator`
            validator, to decide what needs a docstring or a fix

    usage:
        ```python
        updater = DocstringUpdater(config)
        result = updater.update_file(Path("src/main.py"))

        print(f"generated: {result['generated']}")
        print(f"updated: {result['updated']}")
        ```
    """

    config: Config
    builder: DocstringBuilder
    validator: MDFValidator

    def __init__(self, config: Config, todoc_message: str = DEFAULT_TODOC_MESSAGE) -> None:
        self.config = config
        self.builder = DocstringBuilder(config, todoc_message)
        self.validator = MDFValidator(config)

    def update_file(self, file_path: Path, fix_malformed: bool = False) -> UpdateResult:
        """
        add missing docstrings to a file, and optionally rebuild outdated ones

        arguments:
            `file_path: Path`
                path to python file
            `fix_malformed: bool = False`
                whether to rebuild docstrings that are outdated or out of order

        returns: `UpdateResult`
            summary of changes
        """
        result: UpdateResult = {"generated": 0, "updated": 0, "skipped": 0, "malformed": 0}

        elements = analyse_file(file_path)
        if elements is None:
            return result

        replacements: list[tuple[int, int, list[str]]] = []
        insertions: list[tuple[int, list[str]]] = []
        source_lines: list[str] | None = None

        for element in elements:
            if element.ignore:
                continue
            if element.element_type == "module" and not self.config.module_docstrings:
                continue

            diagnostics = self.validator.check_element(element)
            if not diagnostics:
                continue

            if element.docstring is None:
                # a one-liner like `def f(): return 1` has nowhere to put one
                if element.insert_line <= element.line_number:
                    result["skipped"] += 1
                    continue

                docstring = self.builder.build(element)
                insertions.append(
                    (element.insert_line, _render_docstring(docstring, element.docstring_indent))
                )
                result["generated"] += 1
                continue

            if any(diagnostic.code.value.startswith("MDW2") for diagnostic in diagnostics):
                result["malformed"] += 1

            fixable = any(
                code.covers(diagnostic.code)
                and not any(other.covers(diagnostic.code) for other in NOT_FIXABLE_CODES)
                for diagnostic in diagnostics
                for code in FIXABLE_CODES
            )
            misplaced = any(diagnostic.code in SUMMARY_LINE_CODES for diagnostic in diagnostics)
            if not (fixable or misplaced):
                continue

            if (
                not fix_malformed
                or element.docstring_start_line is None
                or element.docstring_end_line is None
            ):
                result["skipped"] += 1
                continue

            if not fixable:
                if source_lines is None:
                    source_lines = file_path.read_text(encoding="utf-8").splitlines()
                moved = _move_preamble(
                    source_lines,
                    element.docstring_start_line,
                    self.config.multi_line_summary_on_line,
                )
                if moved is None:
                    result["skipped"] += 1
                else:
                    replacements.append(moved)
                    result["updated"] += 1
                continue

            docstring = self.builder.build(element, element.raw_docstring or element.docstring)
            replacements.append(
                (
                    element.docstring_start_line,
                    element.docstring_end_line,
                    _render_docstring(docstring, element.docstring_indent),
                )
            )
            result["updated"] += 1

        if insertions or replacements:
            _write_changes(file_path, insertions, replacements, self.config.format.line_ending)

        return result


def _move_preamble(
    source_lines: list[str],
    start_line: int,
    summary_line: int,
) -> tuple[int, int, list[str]] | None:
    """
    move a docstring's preamble onto the configured line, leaving the rest as is

    arguments:
        `source_lines: list[str]`
            the file's lines
        `start_line: int`
            1-indexed line the docstring's opening quotes are on
        `summary_line: int`
            1 to put the preamble right after the opening quotes, 2 to put it
            on the line after

    returns: `tuple[int, int, list[str]] | None`
        1-indexed inclusive line range and the lines to replace it with, or
        None if the docstring isn't laid out in a way this can fix
    """

    match = _OPENING_QUOTES.match(source_lines[start_line - 1])
    if match is None:
        return None

    quotes, rest = match.group(1), match.group(2).strip()
    indent = quotes[: len(quotes) - len(quotes.lstrip())]

    if summary_line == 2:
        if not rest:
            return None
        return (start_line, start_line, [quotes, f"{indent}{rest}"])

    if rest:
        return None

    # the preamble is the first line with something on it
    preamble = start_line
    while preamble < len(source_lines) and not source_lines[preamble].strip():
        preamble += 1
    if preamble >= len(source_lines) or '"""' in source_lines[preamble]:
        return None

    return (start_line, preamble + 1, [quotes + source_lines[preamble].strip()])


def _render_docstring(content: str, indent: str) -> list[str]:
    """
    render docstring content as source lines

    arguments:
        `content: str`
            docstring content without quotes
        `indent: str`
            indentation to apply to the docstring block

    returns: `list[str]`
        rendered source lines
    """
    content_lines = content.split("\n")
    if len(content_lines) == 1:
        return [f'{indent}"""{content_lines[0]}"""']

    rendered = [f'{indent}"""{content_lines[0]}']
    rendered.extend(f"{indent}{line}" if line.strip() else "" for line in content_lines[1:])
    rendered.append(f'{indent}"""')
    return rendered


def _write_changes(
    file_path: Path,
    insertions: list[tuple[int, list[str]]],
    replacements: list[tuple[int, int, list[str]]],
    line_ending: str = "auto",
) -> None:
    """
    write docstring changes to a source file

    edits are applied bottom-up, so earlier line numbers stay valid

    arguments:
        `file_path: Path`
            path to python file
        `insertions: list[tuple[int, list[str]]]`
            1-indexed insertion line and source lines to insert
        `replacements: list[tuple[int, int, list[str]]]`
            1-indexed inclusive line range and source lines to replace
        `line_ending: str = "auto"`
            the format line-ending setting. "auto" keeps the file's own
    """

    with file_path.open(encoding="utf-8", newline="") as file:
        source = file.read()
    ending = line_ending_for(line_ending, source)
    has_trailing_newline = source.endswith(("\n", "\r"))
    lines = source.splitlines()

    edits: list[tuple[int, int, list[str]]] = [
        *replacements,
        *((line, line - 1, rendered) for line, rendered in insertions),
    ]
    for start_line, end_line, rendered in sorted(edits, key=lambda edit: edit[0], reverse=True):
        lines[start_line - 1 : end_line] = rendered

    with file_path.open("w", encoding="utf-8", newline="") as file:
        _ = file.write(ending.join(lines) + (ending if has_trailing_newline else ""))
