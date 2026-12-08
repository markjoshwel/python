"""
meadow's configuration

with all my heart, 2025-2026, mark joshwel <mark@joshwel.co>
SPDX-License-Identifier: 0BSD

read from .meadoc.toml, meadoc.toml or pyproject.toml, with the format keys
falling back to ruff's own settings
"""

from __future__ import annotations

import os
from dataclasses import dataclass, field
from pathlib import Path
from typing import Literal, cast

import tomlkit
from libsightseeing import find_project_root
from tomlkit import TOMLDocument
from tomlkit.exceptions import TOMLKitError
from tomlkit.items import Table

from meadoc.errors import ConfigError, Location

# constants
# empty means every python file under the project
DEFAULT_INCLUDE_PATTERNS: list[str] = []

DEFAULT_EXCLUDE_PATTERNS: list[str] = [
    ".bzr",
    ".direnv",
    ".eggs",
    ".git",
    ".git-rewrite",
    ".hg",
    ".ipynb_checkpoints",
    ".mypy_cache",
    ".nox",
    ".pants.d",
    ".pyenv",
    ".pytest_cache",
    ".pytype",
    ".ruff_cache",
    ".svn",
    ".tox",
    ".venv",
    ".vscode",
    "__pycache__",
    "__pypackages__",
    "_build",
    "buck-out",
    "build",
    "dist",
    "node_modules",
    "site-packages",
    "venv",
]

CONFIG_SEARCH_ORDER: list[str] = [
    ".meadoc.toml",
    "meadoc.toml",
    "pyproject.toml",
]

# in the order ruff reads them
RUFF_CONFIG_FILES: list[str] = [
    ".ruff.toml",
    "ruff.toml",
    "pyproject.toml",
]

SUMMARY_LINE_OPTIONS: tuple[int, ...] = (1, 2)
INDENT_STYLE_OPTIONS: tuple[str, ...] = ("space", "tab")
LINE_ENDING_OPTIONS: tuple[str, ...] = ("auto", "lf", "cr-lf", "native")


def line_ending_for(setting: str, text: str | None = None) -> str:
    """
    the line ending to write with

    arguments:
        `setting: str`
            "auto", "lf", "cr-lf" or "native"
        `text: str | None = None`
            what is being written over, if anything. "auto" follows its first
            line ending, or uses lf if there is nothing to follow

    returns: `str`
        the line ending itself
    """

    match setting:
        case "lf":
            return "\n"
        case "cr-lf":
            return "\r\n"
        case "native":
            return os.linesep
        case _:
            pass

    if text is not None:
        newline = text.find("\n")
        if newline > 0 and text[newline - 1] == "\r":
            return "\r\n"

    return "\n"


def _line_ending_option(value: str | None) -> str | None:
    """
    a line-ending value as an option, where an empty string is the older "auto"

    arguments:
        `value: str | None`
            the value as written

    returns: `str | None`
        one of LINE_ENDING_OPTIONS, or None if the value isn't one
    """

    if value == "":
        return "auto"
    return value if value in LINE_ENDING_OPTIONS else None


def _get_bool(table: Table | TOMLDocument, key: str) -> bool | None:
    """
    a boolean from a toml table, or None if it isn't one

    arguments:
        `table: Table | TOMLDocument`
            the TOML table to read from
        `key: str`
            the key to look up

    returns: `bool | None`
        the boolean value if present and valid, None otherwise
    """
    value: object = table.get(key)  # pyright: ignore[reportUnknownMemberType, reportUnknownVariableType]
    if isinstance(value, bool):
        return value
    return None


def _get_int(table: Table | TOMLDocument, key: str) -> int | None:
    """
    an integer from a toml table, or None if it isn't one

    arguments:
        `table: Table | TOMLDocument`
            the TOML table to read from
        `key: str`
            the key to look up

    returns: `int | None`
        the integer value if present and valid, None otherwise
    """
    value: object = table.get(key)  # pyright: ignore[reportUnknownMemberType, reportUnknownVariableType]
    if isinstance(value, int):
        return value
    return None


def _get_str(table: Table | TOMLDocument, key: str) -> str | None:
    """
    a string from a toml table, or None if it isn't one

    arguments:
        `table: Table | TOMLDocument`
            the TOML table to read from
        `key: str`
            the key to look up

    returns: `str | None`
        the string value if present and valid, None otherwise
    """
    value: object = table.get(key)  # pyright: ignore[reportUnknownMemberType, reportUnknownVariableType]
    if isinstance(value, str):
        return value
    return None


def _get_list(table: Table | TOMLDocument, key: str) -> list[object] | None:
    """
    a list from a toml table, or None if it isn't one

    arguments:
        `table: Table | TOMLDocument`
            the TOML table to read from
        `key: str`
            the key to look up

    returns: `list[object] | None`
        the list value if present and valid, None otherwise
    """
    value: object = table.get(key)  # pyright: ignore[reportUnknownMemberType, reportUnknownVariableType]
    if isinstance(value, list):
        return cast(list[object], value)
    return None


def _get_table(table: Table | TOMLDocument, key: str) -> Table | None:
    """
    a table from a toml table or document, or None if it isn't one

    arguments:
        `table: Table | TOMLDocument`
            the TOML table or document to read from
        `key: str`
            the key to look up

    returns: `Table | None`
        the table value if present and valid, None otherwise
    """
    value: object = table.get(key)  # pyright: ignore[reportUnknownMemberType, reportUnknownVariableType]
    # handle both Table and OutOfOrderTableProxy (which can appear in pyproject.toml)
    if isinstance(value, (Table, dict)):
        return cast(Table, value)
    return None


@dataclass
class FormatConfig:
    """
    how `meadoc format` writes docstrings

    each of these falls back to ruff's own setting when meadow's configuration
    doesn't have it

    attributes:
        `line_ending: str = "auto"`
            "auto" keeps each file's own line endings, else "lf", "cr-lf" or
            "native"
        `indent_width: int = 4`
            spaces per level of indentation within a docstring
        `indent_style: Literal["space", "tab"] = "space"`
            whether a level of indentation is spaces or a tab

    methods:
        `def indent()`
            one level of indentation
    """

    line_ending: str = "auto"
    indent_width: int = 4
    indent_style: Literal["space", "tab"] = "space"

    def indent(self) -> str:
        """
        one level of indentation

        returns: `str`
            a tab, or indent-width spaces
        """

        return "\t" if self.indent_style == "tab" else " " * self.indent_width


@dataclass
class GenerateConfig:
    """
    how `meadoc generate` writes markdown

    attributes:
        `external_link_reference: str = "meadoc.toml"`
            file to store external link definitions in
        `line_ending: str = "auto"`
            "auto" keeps the output file's line endings, or uses lf for a new
            one, else "lf", "cr-lf" or "native"
        `indent_width: int = 2`
            spaces per level of list nesting
        `indent_style: Literal["space", "tab"] = "space"`
            whether a level of nesting is spaces or a tab
        `external_links: dict[str, str]`
            type names to their documentation urls
        `starting_header_level: Literal[1, 2, 3, 4, 5, 6] = 2`
            header level of the api reference title
        `include_toc: bool = True`
            whether to include a table of contents

    methods:
        `def indent()`
            one level of list nesting
    """

    external_link_reference: str = "meadoc.toml"
    line_ending: str = "auto"
    indent_width: int = 2
    indent_style: Literal["space", "tab"] = "space"
    external_links: dict[str, str] = field(default_factory=dict)
    starting_header_level: Literal[1, 2, 3, 4, 5, 6] = 2
    include_toc: bool = True

    def indent(self) -> str:
        """
        one level of list nesting

        returns: `str`
            a tab, or indent-width spaces
        """

        return "\t" if self.indent_style == "tab" else " " * self.indent_width


@dataclass
class Config:
    """
    meadow's configuration

    attributes:
        `include: list[str]`
            glob patterns for files to include
        `exclude: list[str]`
            glob patterns for files to exclude
        `respect_gitignore: bool = True`
            whether to respect .gitignore files
        `multi_line_summary_on_line: Literal[1, 2] = 2`
            which line a multi-line docstring's preamble goes on: 1 right
            after the opening quotes, 2 on the line after
        `module_docstrings: bool = False`
            whether to process module-level docstrings
        `ignore: list[str]`
            error codes or names to never report, e.g. "MDW100" or
            "missingDocstring"; category codes like "MDW300" cover the category
        `small_function_lines: int = 0`
            functions and methods whose body is at most this many lines (not
            counting the docstring, blank lines and comments) may go without a
            docstring, or have one with only a preamble; 0 turns this off
        `root: Path`
            directory the configuration was loaded from, which include and
            exclude patterns are relative to
        `format: FormatConfig`
            format subcommand configuration
        `generate: GenerateConfig`
            generate subcommand configuration

    methods:
        `def default()`
            a configuration with default values
        `def load()`
            load the configuration for a directory
        `def to_example_toml()`
            the configuration as example toml

    usage:
        ```python
        config = Config.load()
        print(config.format.indent_width)
        ```
    """

    include: list[str] = field(default_factory=list)
    exclude: list[str] = field(default_factory=list)
    respect_gitignore: bool = True
    multi_line_summary_on_line: Literal[1, 2] = 2
    module_docstrings: bool = False
    ignore: list[str] = field(default_factory=list)
    small_function_lines: int = 0
    root: Path = field(default_factory=Path.cwd)
    format: FormatConfig = field(default_factory=FormatConfig)
    generate: GenerateConfig = field(default_factory=GenerateConfig)

    @classmethod
    def default(cls) -> Config:
        """
        a configuration with default values

        returns: `Config`
            configuration populated with default values
        """
        return cls(
            include=list(DEFAULT_INCLUDE_PATTERNS),
            exclude=list(DEFAULT_EXCLUDE_PATTERNS),
            respect_gitignore=True,
            multi_line_summary_on_line=2,
            format=FormatConfig(),
            generate=GenerateConfig(),
        )

    @classmethod
    def load(cls, start_path: Path | None = None) -> Config:
        """
        the configuration for wherever meadow is run from

        the project root is the nearest directory, at or above `start_path`, with a
        .meadoc.toml, meadoc.toml or pyproject.toml in it, and the first of those
        there is read. a pyproject.toml without a [tool.meadoc] table means defaults

        arguments:
            `start_path: Path | None = None`
                directory to start searching from (defaults to cwd)

        raises:
            `ConfigError`
                if a config file exists but cannot be parsed

        returns: `Config`
            loaded configuration with defaults applied
        """
        config = cls.default()

        if start_path is None:
            start_path = Path.cwd()

        config.root = find_project_root(start_path, CONFIG_SEARCH_ORDER) or start_path.resolve()
        config._load_ruff_config()

        for filename in CONFIG_SEARCH_ORDER:
            config_path = config.root.joinpath(filename)
            if not config_path.is_file():
                continue

            try:
                _ = config._load_from_file(config_path)
            except ConfigError:
                raise
            except Exception as exc:
                raise ConfigError(
                    message=f"Failed to parse {filename}: {exc}",
                    location=Location(line=1, column=0, file=str(config_path)),
                ) from exc

            return config

        return config

    def _load_ruff_config(self) -> None:
        """
        take indent-width, indent-style and line-ending from ruff's configuration

        only the first of ruff's configuration files in the project root is read, as
        ruff does. one that can't be read is passed over, as that's ruff's to report
        """

        for filename in RUFF_CONFIG_FILES:
            path = self.root.joinpath(filename)
            if not path.is_file():
                continue

            try:
                document = tomlkit.parse(path.read_text(encoding="utf-8"))
            except (OSError, UnicodeDecodeError, TOMLKitError):
                return

            table: Table | TOMLDocument | None = document
            if filename == "pyproject.toml":
                tool_table = _get_table(document, "tool")
                table = _get_table(tool_table, "ruff") if tool_table else None
            if table is None:
                return

            indent_width = _get_int(table, "indent-width")
            if indent_width is not None and indent_width > 0:
                self.format.indent_width = indent_width

            format_table = _get_table(table, "format")
            if format_table is not None:
                indent_style = _get_str(format_table, "indent-style")
                if indent_style in INDENT_STYLE_OPTIONS:
                    self.format.indent_style = cast(Literal["space", "tab"], indent_style)

                line_ending = _line_ending_option(_get_str(format_table, "line-ending"))
                if line_ending is not None:
                    self.format.line_ending = line_ending

            return

    def _load_from_file(self, path: Path) -> bool:
        """
        read meadow's table from a configuration file

        arguments:
            `path: Path`
                path to the configuration file

        raises:
            `ConfigError`
                if the file cannot be read or contains invalid values

        returns: `bool`
            whether the file had a meadoc table
        """
        try:
            content = path.read_text(encoding="utf-8")
            doc: TOMLDocument = tomlkit.parse(content)
        except OSError as exc:
            raise ConfigError(
                message=f"Cannot read config file: {exc}",
                location=Location(line=1, column=0, file=str(path)),
            ) from exc

        # determine the config table based on file type
        config_table: Table | None = None

        if path.name == "pyproject.toml":
            tool_table = _get_table(doc, "tool")
            if tool_table:
                config_table = _get_table(tool_table, "meadoc")
        else:
            config_table = _get_table(doc, "meadoc")

        if config_table is None:
            return False

        # load top-level options
        include_value = _get_list(config_table, "include")
        if include_value:
            self.include = [str(item) for item in include_value]

        exclude_value = _get_list(config_table, "exclude")
        if exclude_value:
            self.exclude = [str(item) for item in exclude_value]

        respect_value = _get_bool(config_table, "respect-gitignore")
        if respect_value is not None:
            self.respect_gitignore = respect_value

        # older READMEs put these under [meadoc.format],
        # so read them from there too, with the top level taking precedence
        format_table = _get_table(config_table, "format")

        summary_value = _get_int(config_table, "multi-line-summary-on-line")
        if summary_value is None and format_table:
            summary_value = _get_int(format_table, "multi-line-summary-on-line")
        if summary_value is not None and summary_value in SUMMARY_LINE_OPTIONS:
            self.multi_line_summary_on_line = cast(Literal[1, 2], summary_value)

        module_docstrings = _get_bool(config_table, "module-docstrings")
        if module_docstrings is None and format_table:
            module_docstrings = _get_bool(format_table, "module-docstrings")
        if module_docstrings is not None:
            self.module_docstrings = module_docstrings

        ignore_value = _get_list(config_table, "ignore")
        if ignore_value is not None:
            self.ignore = [str(item) for item in ignore_value]

        small_function_lines = _get_int(config_table, "small-function-lines")
        if small_function_lines is not None and small_function_lines >= 0:
            self.small_function_lines = small_function_lines

        if format_table:
            self._load_format_config(format_table)

        generate_table = _get_table(config_table, "generate")
        if generate_table:
            self._load_generate_config(generate_table)

        return True

    def _load_format_config(self, table: Table) -> None:
        """
        read the [meadoc.format] table

        arguments:
            `table: Table`
                the [meadoc.format] or [tool.meadoc.format] table
        """

        line_ending = _line_ending_option(_get_str(table, "line-ending"))
        if line_ending is not None:
            self.format.line_ending = line_ending

        indent_width = _get_int(table, "indent-width")
        if indent_width is not None and indent_width > 0:
            self.format.indent_width = indent_width

        indent_style = _get_str(table, "indent-style")
        if indent_style is not None and indent_style in INDENT_STYLE_OPTIONS:
            self.format.indent_style = cast(Literal["space", "tab"], indent_style)

    def _load_generate_config(self, table: Table) -> None:
        """
        read the [meadoc.generate] table

        arguments:
            `table: Table`
                the [meadoc.generate] or [tool.meadoc.generate] table
        """

        external_link_ref = _get_str(table, "external-link-reference")
        if external_link_ref is not None:
            self.generate.external_link_reference = external_link_ref

        header_level = _get_int(table, "starting-header-level")
        if header_level is not None and 1 <= header_level <= 6:
            self.generate.starting_header_level = cast(Literal[1, 2, 3, 4, 5, 6], header_level)

        include_toc = _get_bool(table, "include-toc")
        if include_toc is not None:
            self.generate.include_toc = include_toc

        line_ending = _line_ending_option(_get_str(table, "line-ending"))
        if line_ending is not None:
            self.generate.line_ending = line_ending

        indent_width = _get_int(table, "indent-width")
        if indent_width is not None and indent_width > 0:
            self.generate.indent_width = indent_width

        indent_style = _get_str(table, "indent-style")
        if indent_style is not None and indent_style in INDENT_STYLE_OPTIONS:
            self.generate.indent_style = cast(Literal["space", "tab"], indent_style)

        external_links = _get_table(table, "external-links")
        if external_links:
            links_dict: dict[str, str] = {}
            for key_obj, value_obj in external_links.items():  # pyright: ignore[reportUnknownVariableType]
                key: object = key_obj  # pyright: ignore[reportUnknownVariableType]
                value: object = value_obj  # pyright: ignore[reportUnknownVariableType]
                links_dict[str(cast(object, key))] = str(cast(object, value))
            self.generate.external_links = links_dict

    def to_example_toml(self, table_name: str = "meadoc") -> str:
        """
        the configuration as example toml

        arguments:
            `table_name: str = "meadoc"`
                the table name to use, "meadoc" or "tool.meadoc"

        returns: `str`
            the toml, with comments
        """

        def strings(values: list[str]) -> list[str]:
            return [f'    "{value}",' for value in values]

        lines: list[str] = [
            f"[{table_name}]",
            "# files to look at, as gitignore-style patterns relative to the project root.",
            "# no include patterns means every python file",
            "include = [",
            *strings(self.include),
            "]",
            "exclude = [",
            *strings(self.exclude),
            "]",
            f"respect-gitignore = {str(self.respect_gitignore).lower()}",
            "",
            "# whether module docstrings are checked and generated",
            f"module-docstrings = {str(self.module_docstrings).lower()}",
            "",
            "# error codes or names to never report, like MDW100 or missingDocstring.",
            "# a category code (MDW100, MDW200, MDW300) covers its whole category",
            "ignore = [" + ", ".join(f'"{code}"' for code in self.ignore) + "]",
            "",
            "# functions whose body is at most this many lines (not counting the",
            "# docstring, blank lines or comments) may go without a docstring, or",
            "# have only a preamble. 0 turns this off",
            f"small-function-lines = {self.small_function_lines}",
            "",
            "# where a multi-line docstring's preamble goes: 1 right after the",
            "# opening quotes, as PEP 257 has it, or 2 on the line after",
            f"multi-line-summary-on-line = {self.multi_line_summary_on_line}",
            "",
            f"[{table_name}.format]",
            "# how meadoc format writes docstrings. each falls back to ruff's own",
            "# setting, then to the value here",
            f'line-ending = "{self.format.line_ending}"  # auto, lf, cr-lf or native',
            f"indent-width = {self.format.indent_width}",
            f'indent-style = "{self.format.indent_style}"  # space or tab',
            "",
            f"[{table_name}.generate]",
            "# how meadoc generate writes markdown",
            f'line-ending = "{self.generate.line_ending}"  # auto, lf, cr-lf or native',
            f"indent-width = {self.generate.indent_width}",
            f'indent-style = "{self.generate.indent_style}"  # space or tab',
            f"starting-header-level = {self.generate.starting_header_level}",
            f"include-toc = {str(self.generate.include_toc).lower()}",
            "",
            "# types found outside your code are added here with an empty url,",
            "# for you to fill in. standard library types are linked already",
            f'external-link-reference = "{self.generate.external_link_reference}"',
            "",
            f"[{table_name}.generate.external-links]",
            *(f'"{key}" = "{value}"' for key, value in self.generate.external_links.items()),
        ]

        return "\n".join(lines) + "\n"
