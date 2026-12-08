"""
meadow's error codes, diagnostics and exceptions

with all my heart, 2025-2026, mark joshwel <mark@joshwel.co>
SPDX-License-Identifier: 0BSD
"""

from __future__ import annotations

from dataclasses import dataclass, field
from enum import Enum, auto
from typing import TYPE_CHECKING

from typing_extensions import override

if TYPE_CHECKING:
    from collections.abc import Iterable, Iterator


# constants
ERROR_PREFIX: str = "MDW"


class MeadowError(Exception):
    """
    base class of meadow's exceptions, so one except clause catches them all

    attributes:
        `message: str`
            what went wrong
        `location: Location | None`
            where it went wrong, if anywhere in particular
    """

    message: str
    location: Location | None

    def __init__(
        self,
        message: str,
        location: Location | None = None,
    ) -> None:
        self.message = message
        self.location = location
        super().__init__(message)

    @override
    def __str__(self) -> str:
        if self.location:
            return f"{self.location}: {self.message}"
        return self.message


class ConfigError(MeadowError):
    """a configuration file that can't be read or parsed"""


class ParseError(MeadowError):
    """a docstring that can't be parsed"""


class ValidationError(MeadowError):
    """a docstring that can't be checked against its code"""


class GenerationError(MeadowError):
    """a docstring that can't be generated or written"""


class ErrorSeverity(Enum):
    """
    how serious a diagnostic is

    attributes:
        `ERROR: ErrorSeverity`
            a malformed docstring, or a file that couldn't be read
        `WARNING: ErrorSeverity`
            a missing or outdated docstring
        `INFO: ErrorSeverity`
            for anything only worth mentioning
    """

    ERROR = auto()
    WARNING = auto()
    INFO = auto()


class ErrorCode(Enum):
    """
    meadow's error codes, each valued as its code, like "MDW100"

    MDW1xx is for missing docstrings, MDW2xx for malformed ones, and MDW3xx
    for outdated ones. each code also has a severity, a description, and a
    camelCase name (its `slug`)

    codes marked unused are never reported, as nothing in the format can cause
    them. they're kept so no code's number changes, and so ignoring one is
    still valid
    """

    # MDW1xx: missing docstring issues
    MISSING_DOCSTRING = "MDW100"
    NOT_AN_MDF_DOCSTRING = "MDW101"
    OTHER_FORMAT_DOCSTRING = "MDW102"

    # MDW2xx: malformed docstring issues
    MALFORMED_MDF_DOCSTRING = "MDW200"
    MISSING_PREAMBLE = "MDW201"
    INVALID_CLASS_DECLARATION = "MDW202"  # unused: no section lists classes
    INVALID_CLASS_ATTRIBUTE_DECLARATION = "MDW203"
    INVALID_FUNCTION_DECLARATION = "MDW204"
    INVALID_FUNCTION_ARGUMENT_DECLARATION = "MDW205"
    INVALID_VARIABLE_DECLARATION = "MDW206"  # unused: no section lists module variables
    INVALID_RETURN_TYPE_ANNOTATION = "MDW207"
    UNKNOWN_RAISES_CLASS = "MDW208"
    MISSING_BACKTICKS = "MDW209"
    MISSPELLED_SECTION_NAME = "MDW210"
    MISSING_SECTION_COLON = "MDW211"
    INVALID_INDENTATION = "MDW212"
    SECTIONS_OUT_OF_ORDER = "MDW213"
    MULTI_LINE_SUMMARY_FIRST_LINE = "MDW214"
    MULTI_LINE_SUMMARY_SECOND_LINE = "MDW215"
    INCOMPLETE_MDF_DOCSTRING = "MDW216"  # unused: reported as MDW323 or MDW325
    DUPLICATE_CLASS_DECLARATION = "MDW217"  # unused: no section lists classes
    DUPLICATE_CLASS_ATTRIBUTE_DECLARATION = "MDW218"
    DUPLICATE_FUNCTION_DECLARATION = "MDW219"
    DUPLICATE_FUNCTION_ARGUMENT_DECLARATION = "MDW220"
    DUPLICATE_VARIABLE_DECLARATION = "MDW221"  # unused: no section lists module variables
    DUPLICATE_RETURN_TYPE_ANNOTATION = "MDW222"
    DUPLICATE_RAISES_CLASS = "MDW223"

    # MDW3xx: outdated docstring issues
    OUTDATED_MDF_DOCSTRING = "MDW300"
    OUTDATED_CLASS_DECLARATION = "MDW301"  # unused: no section lists classes
    OUTDATED_CLASS_ATTRIBUTE_DECLARATION = "MDW302"
    OUTDATED_FUNCTION_DECLARATION = "MDW303"  # unused: listed signatures may be shortened
    OUTDATED_FUNCTION_ARGUMENT_DECLARATION = "MDW304"
    OUTDATED_VARIABLE_DECLARATION = "MDW306"  # unused: no section lists module variables
    OUTDATED_RETURN_TYPE_ANNOTATION = "MDW305"
    OUTDATED_RAISES_CLASS = "MDW307"  # unused: raises entries have no type to go out of date
    EXTRA_CLASS_DECLARATION = "MDW308"  # unused: no section lists classes
    EXTRA_CLASS_ATTRIBUTE_DECLARATION = "MDW309"
    EXTRA_FUNCTION_DECLARATION = "MDW310"
    EXTRA_FUNCTION_ARGUMENT_DECLARATION = "MDW311"
    EXTRA_VARIABLE_DECLARATION = "MDW312"  # unused: no section lists module variables
    EXTRA_RETURN_TYPE_ANNOTATION = "MDW313"
    EXTRA_RAISES_CLASS = "MDW314"  # unused: an exception can come from anything called
    MISSING_CLASS_DECLARATION = "MDW315"  # unused: no section lists classes
    MISSING_CLASS_ATTRIBUTE_DECLARATION = "MDW316"
    MISSING_FUNCTION_DECLARATION = "MDW317"
    MISSING_FUNCTION_ARGUMENT_DECLARATION = "MDW318"
    MISSING_VARIABLE_DECLARATION = "MDW319"  # unused: no section lists module variables
    MISSING_RETURN_TYPE_ANNOTATION = "MDW320"  # unused: reported as MDW209 or MDW207
    MISSING_RAISES_CLASS = "MDW321"  # unused: raises is optional
    MISSING_PREAMBLE_SECTION = "MDW322"  # unused: reported as MDW201
    MISSING_INCOMING_SECTION = "MDW323"
    MISSING_OUTGOING_SECTION = "MDW324"  # unused: outgoing sections are optional
    MISSING_RETURNS_SECTION = "MDW325"
    MISSING_RAISES_SECTION = "MDW326"  # unused: raises is optional

    @property
    def slug(self) -> str:
        """
        the camelCase name of this code, as listed in the README

        returns: `str`
            e.g. "missingDocstring" for MDW100
        """
        first, *rest = self.name.lower().split("_")
        return first + "".join(part.capitalize() for part in rest)

    def covers(self, other: ErrorCode) -> bool:
        """
        whether ignoring this code also ignores another

        a category code (one ending in "00", like MDW300) covers every code in
        its category

        arguments:
            `other: ErrorCode`
                the code to check

        returns: `bool`
            true if `other` is this code or falls under it
        """
        if self is other:
            return True
        return self.value.endswith("00") and other.value[:4] == self.value[:4]

    @staticmethod
    def resolve(tokens: Iterable[str]) -> tuple[set[ErrorCode], list[str]]:
        """
        resolve codes or names like "MDW311" or "missingDocstring" to error codes

        arguments:
            `tokens: Iterable[str]`
                codes or camelCase names, matched case-insensitively

        returns: `tuple[set[ErrorCode], list[str]]`
            the resolved codes, and any tokens that matched nothing
        """
        lookup: dict[str, ErrorCode] = {}
        for code in ErrorCode:
            lookup[code.value.lower()] = code
            lookup[code.slug.lower()] = code

        codes: set[ErrorCode] = set()
        unknown: list[str] = []
        for token in tokens:
            token = token.strip()
            if not token:
                continue
            found = lookup.get(token.lower())
            if found is None:
                unknown.append(token)
            else:
                codes.add(found)

        return codes, unknown

    @property
    def severity(self) -> ErrorSeverity:
        """
        how serious this code is, going by its category

        returns: `ErrorSeverity`
            warnings for MDW1xx and MDW3xx, errors for MDW2xx
        """
        code_num = int(self.value[3:])

        # MDW1xx: missing docstrings are warnings
        if 100 <= code_num < 200:
            return ErrorSeverity.WARNING

        # MDW2xx: malformed are errors
        if 200 <= code_num < 300:
            return ErrorSeverity.ERROR

        # MDW3xx: outdated are warnings
        if 300 <= code_num < 400:
            return ErrorSeverity.WARNING

        return ErrorSeverity.ERROR

    @property
    def description(self) -> str:
        """
        a short description of this code

        returns: `str`
            the description, or "unknown error" if it has none
        """
        descriptions: dict[ErrorCode, str] = {
            ErrorCode.MISSING_DOCSTRING: "missing docstring",
            ErrorCode.NOT_AN_MDF_DOCSTRING: ("docstring is not in meadow Docstring Format"),
            ErrorCode.OTHER_FORMAT_DOCSTRING: ("docstring appears to be in another format"),
            ErrorCode.MALFORMED_MDF_DOCSTRING: ("malformed meadow Docstring Format docstring"),
            ErrorCode.MISSING_PREAMBLE: "missing preamble section",
            ErrorCode.INVALID_CLASS_DECLARATION: ("invalid class declaration syntax"),
            ErrorCode.INVALID_CLASS_ATTRIBUTE_DECLARATION: (
                "invalid class attribute declaration syntax"
            ),
            ErrorCode.INVALID_FUNCTION_DECLARATION: ("invalid function declaration syntax"),
            ErrorCode.INVALID_FUNCTION_ARGUMENT_DECLARATION: (
                "invalid function argument declaration syntax"
            ),
            ErrorCode.INVALID_VARIABLE_DECLARATION: "invalid variable declaration syntax",
            ErrorCode.INVALID_RETURN_TYPE_ANNOTATION: "invalid return type annotation",
            ErrorCode.UNKNOWN_RAISES_CLASS: "unknown exception class in raises section",
            ErrorCode.MISSING_BACKTICKS: "missing backticks around code element",
            ErrorCode.MISSPELLED_SECTION_NAME: "misspelled section name",
            ErrorCode.MISSING_SECTION_COLON: "missing colon after section name",
            ErrorCode.INVALID_INDENTATION: "invalid indentation",
            ErrorCode.SECTIONS_OUT_OF_ORDER: "sections are not in the correct order",
            ErrorCode.MULTI_LINE_SUMMARY_FIRST_LINE: (
                "multi-line summary should start on first line"
            ),
            ErrorCode.MULTI_LINE_SUMMARY_SECOND_LINE: (
                "multi-line summary should start on second line"
            ),
            ErrorCode.INCOMPLETE_MDF_DOCSTRING: ("incomplete meadow Docstring Format docstring"),
            ErrorCode.DUPLICATE_CLASS_DECLARATION: "duplicate class declaration",
            ErrorCode.DUPLICATE_CLASS_ATTRIBUTE_DECLARATION: (
                "duplicate class attribute declaration"
            ),
            ErrorCode.DUPLICATE_FUNCTION_DECLARATION: ("duplicate function declaration"),
            ErrorCode.DUPLICATE_FUNCTION_ARGUMENT_DECLARATION: (
                "duplicate function argument declaration"
            ),
            ErrorCode.DUPLICATE_VARIABLE_DECLARATION: ("duplicate variable declaration"),
            ErrorCode.DUPLICATE_RETURN_TYPE_ANNOTATION: ("duplicate return type annotation"),
            ErrorCode.DUPLICATE_RAISES_CLASS: "duplicate raises class",
            ErrorCode.OUTDATED_MDF_DOCSTRING: ("outdated meadow Docstring Format docstring"),
            ErrorCode.OUTDATED_CLASS_DECLARATION: "outdated class declaration",
            ErrorCode.OUTDATED_CLASS_ATTRIBUTE_DECLARATION: (
                "outdated class attribute declaration"
            ),
            ErrorCode.OUTDATED_FUNCTION_DECLARATION: ("outdated function declaration"),
            ErrorCode.OUTDATED_FUNCTION_ARGUMENT_DECLARATION: (
                "outdated function argument declaration"
            ),
            ErrorCode.OUTDATED_VARIABLE_DECLARATION: ("outdated variable declaration"),
            ErrorCode.OUTDATED_RETURN_TYPE_ANNOTATION: ("outdated return type annotation"),
            ErrorCode.OUTDATED_RAISES_CLASS: "outdated raises class",
            ErrorCode.EXTRA_CLASS_DECLARATION: ("extra class declaration in docstring"),
            ErrorCode.EXTRA_CLASS_ATTRIBUTE_DECLARATION: (
                "extra class attribute declaration in docstring"
            ),
            ErrorCode.EXTRA_FUNCTION_DECLARATION: ("extra function declaration in docstring"),
            ErrorCode.EXTRA_FUNCTION_ARGUMENT_DECLARATION: (
                "extra function argument declaration in docstring"
            ),
            ErrorCode.EXTRA_VARIABLE_DECLARATION: ("extra variable declaration in docstring"),
            ErrorCode.EXTRA_RETURN_TYPE_ANNOTATION: ("extra return type annotation in docstring"),
            ErrorCode.EXTRA_RAISES_CLASS: "extra raises class in docstring",
            ErrorCode.MISSING_CLASS_DECLARATION: ("missing class declaration in docstring"),
            ErrorCode.MISSING_CLASS_ATTRIBUTE_DECLARATION: (
                "missing class attribute declaration in docstring"
            ),
            ErrorCode.MISSING_FUNCTION_DECLARATION: ("missing function declaration in docstring"),
            ErrorCode.MISSING_FUNCTION_ARGUMENT_DECLARATION: (
                "missing function argument declaration in docstring"
            ),
            ErrorCode.MISSING_VARIABLE_DECLARATION: ("missing variable declaration in docstring"),
            ErrorCode.MISSING_RETURN_TYPE_ANNOTATION: (
                "missing return type annotation in docstring"
            ),
            ErrorCode.MISSING_RAISES_CLASS: "missing raises class in docstring",
            ErrorCode.MISSING_PREAMBLE_SECTION: "missing preamble section",
            ErrorCode.MISSING_INCOMING_SECTION: "missing incoming signatures section",
            ErrorCode.MISSING_OUTGOING_SECTION: "missing outgoing signatures section",
            ErrorCode.MISSING_RETURNS_SECTION: "missing returns section",
            ErrorCode.MISSING_RAISES_SECTION: "missing raises section",
        }
        return descriptions.get(self, "unknown error")


@dataclass(frozen=True, slots=True)
class Location:
    """
    a place in a source file

    attributes:
        `line: int`
            line number, from 1
        `column: int`
            column number, from 0
        `file: str | None = None`
            path to the file, if there is one

    usage:
        ```python
        print(Location(line=42, column=5, file="src/main.py"))  # src/main.py:42:5
        ```
    """

    line: int
    column: int
    file: str | None = None

    @override
    def __str__(self) -> str:
        """
        the location as "file:line:column", or "line X, column Y" without a file

        returns: `str`
            the formatted location
        """
        if self.file:
            return f"{self.file}:{self.line}:{self.column}"
        return f"line {self.line}, column {self.column}"


@dataclass(frozen=True, slots=True)
class Diagnostic:
    """
    one issue found in a docstring

    attributes:
        `code: ErrorCode`
            what kind of issue it is
        `message: str`
            what's wrong, specifically
        `line: int`
            line it was found on
        `column: int`
            column it was found at
        `severity: ErrorSeverity`
            taken from the code

    usage:
        ```python
        diagnostic = Diagnostic(ErrorCode.MISSING_PREAMBLE, "missing preamble", 10, 0)
        print(diagnostic)  # MDW201: missing preamble (line 10, col 0)
        ```
    """

    code: ErrorCode
    message: str
    line: int
    column: int
    severity: ErrorSeverity = field(init=False)

    def __post_init__(self) -> None:
        object.__setattr__(self, "severity", self.code.severity)

    @override
    def __str__(self) -> str:
        """
        the diagnostic as "CODE: message (line X, col Y)"

        returns: `str`
            the formatted diagnostic
        """
        return f"{self.code.value}: {self.message} (line {self.line}, col {self.column})"


class DiagnosticCollection:
    """
    the diagnostics found in a file, or across several

    attributes:
        `diagnostics: list[Diagnostic]`
            the diagnostics, in the order they were added

    usage:
        ```python
        diagnostics = DiagnosticCollection()
        diagnostics.add_error(ErrorCode.MISSING_DOCSTRING, "no docstring", line=1)

        if diagnostics.has_warnings():
            for diagnostic in diagnostics.get_by_severity(ErrorSeverity.WARNING):
                print(diagnostic)
        ```
    """

    def __init__(self) -> None:
        """an empty collection"""
        self.diagnostics: list[Diagnostic] = []

    def add(self, diagnostic: Diagnostic) -> None:
        """
        add a diagnostic

        arguments:
            `diagnostic: Diagnostic`
                the diagnostic to add
        """
        self.diagnostics.append(diagnostic)

    def add_error(
        self,
        code: ErrorCode,
        message: str,
        line: int,
        column: int = 0,
    ) -> None:
        """
        add a diagnostic made from its parts

        arguments:
            `code: ErrorCode`
                what kind of issue it is
            `message: str`
                what's wrong, specifically
            `line: int`
                line it was found on
            `column: int = 0`
                column it was found at
        """
        self.add(Diagnostic(code, message, line, column))

    def has_errors(self) -> bool:
        """
        whether any diagnostic is an error

        returns: `bool`
            true if any diagnostic has ERROR severity
        """
        return any(d.severity == ErrorSeverity.ERROR for d in self.diagnostics)

    def has_warnings(self) -> bool:
        """
        whether any diagnostic is a warning

        returns: `bool`
            true if any diagnostic has WARNING severity
        """
        return any(d.severity == ErrorSeverity.WARNING for d in self.diagnostics)

    def get_by_severity(self, severity: ErrorSeverity) -> list[Diagnostic]:
        """
        the diagnostics of one severity

        arguments:
            `severity: ErrorSeverity`
                the severity to keep

        returns: `list[Diagnostic]`
            the diagnostics with that severity
        """
        return [d for d in self.diagnostics if d.severity == severity]

    def __len__(self) -> int:
        """
        how many diagnostics there are

        returns: `int`
            the number of diagnostics
        """
        return len(self.diagnostics)

    def __iter__(self) -> Iterator[Diagnostic]:
        """
        the diagnostics, in the order they were added

        returns: `Iterator[Diagnostic]`
            an iterator over the diagnostics
        """
        return iter(self.diagnostics)
