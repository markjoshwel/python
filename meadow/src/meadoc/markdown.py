"""
markdown api references from MDF docstrings, for `meadoc generate`

with all my heart, 2025-2026, mark joshwel <mark@joshwel.co>
SPDX-License-Identifier: 0BSD
"""

import ast
import sys
from contextlib import suppress
from pathlib import Path
from typing import NewType, cast

import tomlkit
from tomlkit import TOMLDocument
from tomlkit.container import OutOfOrderTableProxy
from tomlkit.exceptions import TOMLKitError
from tomlkit.items import Table

from .config import GenerateConfig
from .parser import (
    ExceptionDoc,
    FunctionDoc,
    ParameterDoc,
    ReturnDoc,
    SectionType,
)
from .stdlib_links import STDLIB_LINKS
from .validator import CodeElement, analyse_file

# type alias for markdown content
Markdown = NewType("Markdown", str)

# standard library modules for external link auto-discovery
STDLIB_MODULES: frozenset[str] = frozenset(
    [
        *sys.builtin_module_names,
        # common stdlib modules that might be imported
        "abc",
        "argparse",
        "ast",
        "asyncio",
        "base64",
        "bisect",
        "builtins",
        "calendar",
        "collections",
        "concurrent",
        "configparser",
        "contextlib",
        "copy",
        "csv",
        "ctypes",
        "dataclasses",
        "datetime",
        "decimal",
        "difflib",
        "dis",
        "enum",
        "fractions",
        "functools",
        "glob",
        "graphlib",
        "hashlib",
        "heapq",
        "hmac",
        "html",
        "http",
        "idlelib",
        "imghdr",
        "inspect",
        "io",
        "ipaddress",
        "itertools",
        "json",
        "keyword",
        "linecache",
        "locale",
        "logging",
        "mailbox",
        "math",
        "mimetypes",
        "mmap",
        "multiprocessing",
        "numbers",
        "operator",
        "os",
        "pathlib",
        "pickle",
        "platform",
        "posixpath",
        "pprint",
        "profile",
        "pstats",
        "pty",
        "pwd",
        "queue",
        "quopri",
        "random",
        "re",
        "reprlib",
        "resource",
        "secrets",
        "select",
        "selectors",
        "shelve",
        "shlex",
        "shutil",
        "signal",
        "site",
        "socket",
        "socketserver",
        "sqlite3",
        "ssl",
        "stat",
        "statistics",
        "string",
        "stringprep",
        "struct",
        "subprocess",
        "sunau",
        "symtable",
        "sys",
        "sysconfig",
        "tabnanny",
        "tarfile",
        "telnetlib",
        "tempfile",
        "textwrap",
        "threading",
        "time",
        "timeit",
        "token",
        "tokenize",
        "trace",
        "traceback",
        "tracemalloc",
        "tty",
        "turtle",
        "turtledemo",
        "types",
        "typing",
        "unicodedata",
        "unittest",
        "urllib",
        "uu",
        "uuid",
        "venv",
        "warnings",
        "wave",
        "weakref",
        "webbrowser",
        "winreg",
        "winsound",
        "wsgiref",
        "xdrlib",
        "xml",
        "xmlrpc",
        "zipapp",
        "zipfile",
        "zipimport",
        "zlib",
    ]
)


class MarkdownGenerator:
    """
    builds a markdown api reference from MDF docstrings

    attributes:
        `config: GenerateConfig`
            configuration for markdown generation

    examples:
        ```python
        generator = MarkdownGenerator(config)
        markdown = generator.generate_for_file(Path("src/main.py"))
        ```
    """

    config: GenerateConfig

    def __init__(self, config: GenerateConfig | None = None) -> None:
        """
        a generator using the generate configuration

        arguments:
            `config: GenerateConfig | None = None`
                generate configuration
        """
        self.config = config or GenerateConfig()

    def generate_for_file(self, file_path: Path, _base_path: Path | None = None) -> Markdown:
        """
        the markdown for one python file

        arguments:
            `file_path: Path`
                path to python file
            `_base_path: Path | None = None`
                base path for relative links (unused)

        returns: `Markdown`
            generated markdown content
        """
        elements = analyse_file(file_path)
        if elements is None:
            return Markdown("")

        # collect all element markdown first to check if file has content
        module_name = self._get_module_name(file_path)
        element_sections: list[str] = []

        for element in elements:
            element_md = self._generate_for_element(element)
            if element_md:
                element_sections.append(element_md)

        # skip empty files
        if not element_sections:
            return Markdown("")

        # build output
        base_level = self.config.starting_header_level
        lines: list[str] = []
        lines.append(f"{'#' * (base_level + 1)} {module_name}")

        for section in element_sections:
            lines.append("")
            lines.append(section)

        return Markdown("\n".join(lines))

    def generate_for_files(
        self,
        file_paths: list[Path],
        base_path: Path | None = None,
        title: str = "api reference",
    ) -> Markdown:
        """
        the markdown for several python files, with a title and table of contents

        arguments:
            `file_paths: list[Path]`
                list of paths to python files
            `base_path: Path | None = None`
                base path for relative links
            `title: str = "api reference"`
                document title

        returns: `Markdown`
            generated markdown content
        """
        base_level = self.config.starting_header_level
        lines: list[str] = []
        lines.append(f"{'#' * base_level} {title}")

        # collect all file outputs first
        file_outputs: list[tuple[str, str]] = []  # (module_name, content)
        toc_entries: list[str] = []

        for file_path in file_paths:
            module_name = self._get_module_name(file_path)
            file_md = self.generate_for_file(file_path, base_path)
            if file_md and file_md.strip():
                file_outputs.append((module_name, str(file_md)))
                # add TOC entry
                anchor = module_name.lower().replace(".", "-").replace(" ", "-")
                toc_entries.append(f"- [{module_name}](#{anchor})")

        # if no files had content, return empty
        if not file_outputs:
            return Markdown("")

        # add TOC if enabled
        if self.config.include_toc and toc_entries:
            lines.append("")
            lines.append("## table of contents")
            lines.append("")
            lines.extend(toc_entries)

        # add file contents
        for _module_name, content in file_outputs:
            lines.append("")
            lines.append(content)

        return Markdown("\n".join(lines))

    def _get_module_name(self, file_path: Path) -> str:
        """
        a file's dotted module name, relative to the project root

        arguments:
            `file_path: Path`
                path to python file

        returns: `str`
            module name (e.g., "package.module")
        """
        # try to construct module name from path
        parts: list[str] = []
        current = file_path

        # walk up until we find src or the root
        while current.name and current.name not in ("src", "."):
            if current.suffix == ".py":
                parts.append(current.stem)
            else:
                parts.append(current.name)
            current = current.parent

        # reverse to get correct order
        parts.reverse()

        # join with dots
        return ".".join(parts) if parts else file_path.stem

    def _generate_for_element(self, element: CodeElement) -> str:
        """
        the markdown for one class, function or method

        arguments:
            `element: CodeElement`
                element to document

        returns: `str`
            markdown content
        """
        if not element.docstring:
            return ""

        from meadoc.parser import MDFParser

        parser = MDFParser()
        parsed = parser.parse(element.docstring, element.line_number)

        # a preamble alone is valid MDF when there is nothing else to say
        if parsed.is_other_format or not parsed.preamble:
            return ""

        lines: list[str] = []

        # skip modules
        if element.element_type == "module":
            return ""

        # generate header (truncated)
        header_level = self._get_header_level(element.element_type)
        header = self._build_truncated_header(element)
        lines.append(f"{'#' * header_level} {header}")

        # preamble
        if parsed.preamble:
            lines.append("")
            lines.append(parsed.preamble)

        # signature block for functions/methods
        if element.element_type in ("function", "method"):
            sig = self._build_full_signature(element)
            if sig:
                lines.append("")
                lines.append("- signature:")
                lines.append("")
                lines.append(f"{self.config.indent()}```python")
                lines.append(f"{self.config.indent()}{sig}")
                lines.append(f"{self.config.indent()}```")

        # body - filter out empty strings
        body_content = [line for line in parsed.body if line.strip()]
        if body_content:
            lines.append("")
            lines.extend(body_content)

        # attributes/arguments
        args_section = None
        args_section_type = SectionType.ARGUMENTS
        for section_type in (
            SectionType.ATTRIBUTES,
            SectionType.ARGUMENTS,
            SectionType.PARAMETERS,
        ):
            section = parsed.get_section(section_type)
            if section:
                args_section = section
                args_section_type = section_type
                break

        if args_section and args_section.items:
            lines.append("")
            lines.append(self._format_section_header(args_section_type))
            lines.append("")

            for item in args_section.items:
                if isinstance(item, ParameterDoc):
                    lines.extend(self._format_parameter(item))

        # methods/functions
        funcs_section = None
        funcs_section_type = SectionType.FUNCTIONS
        for section_type in (SectionType.FUNCTIONS, SectionType.METHODS):
            section = parsed.get_section(section_type)
            if section:
                funcs_section = section
                funcs_section_type = section_type
                break

        if funcs_section and funcs_section.items:
            lines.append("")
            lines.append(self._format_section_header(funcs_section_type))
            lines.append("")

            for item in funcs_section.items:
                if isinstance(item, FunctionDoc):
                    lines.extend(self._format_function(item))

        # raises
        raises_section = parsed.get_section(SectionType.RAISES)
        if raises_section and raises_section.items:
            lines.append("")
            lines.append(self._format_section_header(SectionType.RAISES))
            lines.append("")

            for item in raises_section.items:
                if isinstance(item, ExceptionDoc):
                    lines.extend(self._format_exception(item))

        # yields, then returns, which is always last
        for section_type in (SectionType.YIELDS, SectionType.RETURNS):
            section = parsed.get_section(section_type)
            if section and section.items:
                lines.append("")
                lines.append(self._format_section_header(section_type))
                lines.append("")

                for item in section.items:
                    if isinstance(item, ReturnDoc):
                        lines.extend(self._format_return(item))

        # free text after the sections
        postamble = [line for line in parsed.postamble if line.strip()]
        if postamble:
            lines.append("")
            lines.extend(postamble)

        return "\n".join(lines)

    def _build_truncated_header(self, element: CodeElement) -> str:
        """
        an element's header, with its signature shortened

        arguments:
            `element: CodeElement`
                element to build header for

        returns: `str`
            truncated header (e.g., "def name()" or "class Name")
        """
        if element.element_type == "class":
            # classes don't have ()
            return f"class {element.name}"
        else:
            # function or method - truncated to def name()
            return f"def {element.name}()"

    def _build_full_signature(self, element: CodeElement) -> str:
        """
        a function or method's whole signature

        arguments:
            `element: CodeElement`
                element to build signature for

        returns: `str`
            full signature string
        """
        args_str = ""
        if element.arguments:
            arg_parts: list[str] = []
            for arg_name, type_ann, default in element.arguments:
                if type_ann and default:
                    arg_parts.append(f"{arg_name}: {type_ann} = {default}")
                elif type_ann:
                    arg_parts.append(f"{arg_name}: {type_ann}")
                elif default:
                    arg_parts.append(f"{arg_name} = {default}")
                else:
                    arg_parts.append(arg_name)
            args_str = ", ".join(arg_parts)

        return_annotation = ""
        if element.return_annotation:
            return_annotation = f" -> {element.return_annotation}"

        return f"def {element.name}({args_str}){return_annotation}:"

    def _get_header_level(self, element_type: str) -> int:
        """
        the header level for a kind of element

        arguments:
            `element_type: str`
                type of element

        returns: `int`
            header level (number of # characters)
        """
        base = self.config.starting_header_level
        offsets = {
            "module": 1,  # h3 (base=2)
            "class": 2,  # h4 (base=2)
            "function": 2,  # h4 (base=2)
            "method": 3,  # h5 (base=2)
        }
        return base + offsets.get(element_type, 2)

    def _format_section_header(self, section_type: SectionType) -> str:
        """
        a section's header, as a list item

        arguments:
            `section_type: SectionType`
                section type

        returns: `str`
            formatted header
        """
        names = {
            SectionType.ATTRIBUTES: "attributes",
            SectionType.ARGUMENTS: "arguments",
            SectionType.PARAMETERS: "parameters",
            SectionType.FUNCTIONS: "functions",
            SectionType.METHODS: "methods",
            SectionType.RAISES: "raises",
            SectionType.YIELDS: "yields",
            SectionType.RETURNS: "returns",
            SectionType.USAGE: "usage",
        }

        return f"- {names.get(section_type, str(section_type))}:"

    def _format_parameter(self, param: ParameterDoc) -> list[str]:
        """
        a declared parameter or attribute, as a list item

        arguments:
            `param: ParameterDoc`
                parameter documentation

        returns: `list[str]`
            formatted lines
        """
        lines: list[str] = []
        type_str = param.type_annotation or "Any"

        # check if we have a link for this type
        base_type = type_str.split("[")[0].strip()
        link_url: str | None = None

        # check user config first (if user provides a URL, use it)
        if base_type in self.config.external_links:
            user_url = self.config.external_links[base_type]
            if user_url:  # only use if not empty
                link_url = user_url

        # fall back to baked-in stdlib links
        if link_url is None:
            if base_type in STDLIB_LINKS:
                link_url = STDLIB_LINKS[base_type]
            # fallback to module prefix
            elif "." in base_type:
                module_prefix = base_type.split(".")[0]
                if module_prefix in STDLIB_LINKS:
                    link_url = STDLIB_LINKS[module_prefix]

        declaration = f"`{param.name}: {type_str}`"
        if param.default_value:
            declaration = f"`{param.name}: {type_str} = {param.default_value}`"
        if link_url:
            declaration = f"[{declaration}]({link_url})"
        first_line = f"{self.config.indent()}- {declaration}"

        if param.description:
            first_line += "  "  # two spaces for markdown line break
            lines.append(first_line)
            desc = " ".join(param.description)
            lines.append(f"{self.config.indent()}  {desc}")
        else:
            lines.append(first_line)

        return lines

    def _format_function(self, func: FunctionDoc) -> list[str]:
        """
        a listed function or method, as a list item

        only its name is shown, as its own header has the whole signature

        arguments:
            `func: FunctionDoc`
                function documentation

        returns: `list[str]`
            formatted lines
        """
        lines: list[str] = []

        # extract just the function name from the signature
        # signature format: "def name(args) -> return_type"
        func_name = self._extract_function_name(func.signature)
        first_line = f"{self.config.indent()}- `def {func_name}()`"

        if func.description:
            first_line += "  "  # two spaces for markdown line break
            lines.append(first_line)
            desc = " ".join(func.description)
            lines.append(f"{self.config.indent()}  {desc}")
        else:
            lines.append(first_line)

        return lines

    def _extract_function_name(self, signature: str) -> str:
        """
        the function name in a signature

        arguments:
            `signature: str`
                full function signature (e.g., "def foo(arg: int) -> str")

        returns: `str`
            function name only
        """
        # remove 'def ' prefix
        if signature.startswith("def "):
            signature = signature[4:]
        elif signature.startswith("async def "):
            signature = signature[10:]

        # extract name up to opening parenthesis
        if "(" in signature:
            return signature.split("(")[0].strip()

        # fallback: return as-is
        return signature.strip()

    def _format_return(self, ret: ReturnDoc) -> list[str]:
        """
        a return or yield type, as a list item

        arguments:
            `ret: ReturnDoc`
                return documentation

        returns: `list[str]`
            formatted lines
        """
        lines: list[str] = []
        type_str = ret.type_annotation or "Any"

        # check if we have a link for this type
        base_type = type_str.split("[")[0].strip()
        link_url: str | None = None

        # check user config first (if user provides a URL, use it)
        if base_type in self.config.external_links:
            user_url = self.config.external_links[base_type]
            if user_url:  # only use if not empty
                link_url = user_url

        # fall back to baked-in stdlib links
        if link_url is None:
            if base_type in STDLIB_LINKS:
                link_url = STDLIB_LINKS[base_type]
            elif "." in base_type:
                module_prefix = base_type.split(".")[0]
                if module_prefix in STDLIB_LINKS:
                    link_url = STDLIB_LINKS[module_prefix]

        first_line = (
            f"{self.config.indent()}- [`{type_str}`]({link_url})"
            if link_url
            else f"{self.config.indent()}- `{type_str}`"
        )

        if ret.description:
            first_line += "  "
            lines.append(first_line)
            desc = " ".join(ret.description)
            lines.append(f"{self.config.indent()}  {desc}")
        else:
            lines.append(first_line)

        return lines

    def _format_exception(self, exc: ExceptionDoc) -> list[str]:
        """
        an exception, as a list item

        arguments:
            `exc: ExceptionDoc`
                exception documentation

        returns: `list[str]`
            formatted lines
        """
        lines: list[str] = []
        first_line = f"{self.config.indent()}- `{exc.exception_class}`"

        if exc.description:
            first_line += "  "  # two spaces for markdown line break
            lines.append(first_line)
            desc = " ".join(exc.description)
            lines.append(f"{self.config.indent()}  {desc}")
        else:
            lines.append(first_line)

        return lines

    def _format_type_with_link(self, type_str: str) -> str:
        """
        a type, linked to its documentation if there's a url for it

        urls in the configuration win over the baked-in standard library ones

        arguments:
            `type_str: str`
                type annotation string (e.g., "pathlib.Path")

        returns: `str`
            markdown link or plain text
        """
        # clean up the type string - remove generic parameters
        base_type = type_str.split("[")[0].strip()

        # check user config first (user overrides baked-in)
        if base_type in self.config.external_links:
            url = self.config.external_links[base_type]
            if url:
                return f"[{type_str}]({url})"
            return type_str

        # check baked-in stdlib links
        if base_type in STDLIB_LINKS:
            url = STDLIB_LINKS[base_type]
            return f"[{type_str}]({url})"

        # fallback: check if module prefix is in stdlib links
        # e.g., "pathlib.Path" -> try "pathlib"
        if "." in base_type:
            module_prefix = base_type.split(".")[0]
            if module_prefix in STDLIB_LINKS:
                url = STDLIB_LINKS[module_prefix]
                return f"[{type_str}]({url})"

        return type_str

    def collect_external_types(self, file_paths: list[Path]) -> set[str]:
        """
        the types from outside your code that the docstrings mention

        arguments:
            `file_paths: list[Path]`
                list of python files to scan

        returns: `set[str]`
            set of fully qualified type names (e.g., "pathlib.Path")
        """
        external_types: set[str] = set()

        for file_path in file_paths:
            elements = analyse_file(file_path)
            if elements is None:
                continue

            for element in elements:
                if not element.docstring:
                    continue

                from meadoc.parser import MDFParser

                parser = MDFParser()
                parsed = parser.parse(element.docstring, element.line_number)

                if not parsed.is_mdf:
                    continue

                # collect types from arguments/attributes
                for section_type in (
                    SectionType.ARGUMENTS,
                    SectionType.PARAMETERS,
                    SectionType.ATTRIBUTES,
                ):
                    section = parsed.get_section(section_type)
                    if not section:
                        continue
                    for item in section.items:
                        if isinstance(item, ParameterDoc) and item.type_annotation:
                            types = self._extract_types_from_annotation(item.type_annotation)
                            external_types.update(types)

                # collect types from yields and returns
                for section_type in (SectionType.YIELDS, SectionType.RETURNS):
                    section = parsed.get_section(section_type)
                    if not section:
                        continue
                    for item in section.items:
                        if isinstance(item, ReturnDoc) and item.type_annotation:
                            types = self._extract_types_from_annotation(item.type_annotation)
                            external_types.update(types)

                # collect types from raises
                raises_section = parsed.get_section(SectionType.RAISES)
                if raises_section:
                    for item in raises_section.items:
                        if isinstance(item, ExceptionDoc):
                            if "." in item.exception_class:
                                # already fully qualified
                                external_types.add(item.exception_class)
                            else:
                                # check if it's a stdlib exception
                                module = self._guess_exception_module(item.exception_class)
                                if module:
                                    external_types.add(f"{module}.{item.exception_class}")

        return external_types

    def _extract_types_from_annotation(self, annotation: str) -> set[str]:
        """
        the types from outside your code in an annotation

        arguments:
            `annotation: str`
                type annotation string (e.g., "list[pathlib.Path] | None")

        returns: `set[str]`
            set of fully qualified type names
        """
        types: set[str] = set()

        # parse the annotation using ast
        try:
            tree = ast.parse(annotation, mode="eval")
        except (SyntaxError, ValueError):  # ValueError: null bytes, before 3.12
            return types

        for node in ast.walk(tree):
            if isinstance(node, ast.Name):
                # simple name like "Path" - can't determine module
                pass
            elif isinstance(node, ast.Attribute):
                # qualified name like "pathlib.Path"
                if isinstance(node.value, ast.Name):
                    module = node.value.id
                    type_name = node.attr
                    if module in STDLIB_MODULES:
                        types.add(f"{module}.{type_name}")
                    elif module not in ("self", "cls"):
                        # likely third-party
                        types.add(f"{module}.{type_name}")
            elif isinstance(node, ast.Subscript):
                # generic like "list[Path]" - handled by walking
                pass

        return types

    def _guess_exception_module(self, exc_name: str) -> str | None:
        """
        the module an exception class probably comes from

        arguments:
            `exc_name: str`
                exception class name

        returns: `str | None`
            module name if it's a known exception, None otherwise
        """
        # common stdlib exceptions
        builtins_exceptions = {
            "Exception",
            "BaseException",
            "ArithmeticError",
            "AssertionError",
            "AttributeError",
            "BlockingIOError",
            "BrokenPipeError",
            "BufferError",
            "BytesWarning",
            "ChildProcessError",
            "ConnectionAbortedError",
            "ConnectionError",
            "ConnectionRefusedError",
            "ConnectionResetError",
            "DeprecationWarning",
            "EOFError",
            "EnvironmentError",
            "FileExistsError",
            "FileNotFoundError",
            "FloatingPointError",
            "FutureWarning",
            "GeneratorExit",
            "IOError",
            "ImportError",
            "ImportWarning",
            "IndentationError",
            "IndexError",
            "InterruptedError",
            "IsADirectoryError",
            "KeyError",
            "KeyboardInterrupt",
            "LookupError",
            "MemoryError",
            "ModuleNotFoundError",
            "NameError",
            "NotADirectoryError",
            "NotImplementedError",
            "OSError",
            "OverflowError",
            "PendingDeprecationWarning",
            "PermissionError",
            "ProcessLookupError",
            "RecursionError",
            "ReferenceError",
            "ResourceWarning",
            "RuntimeError",
            "RuntimeWarning",
            "StopAsyncIteration",
            "StopIteration",
            "SyntaxError",
            "SyntaxWarning",
            "SystemError",
            "SystemExit",
            "TabError",
            "TimeoutError",
            "TypeError",
            "UnboundLocalError",
            "UnicodeDecodeError",
            "UnicodeEncodeError",
            "UnicodeError",
            "UnicodeTranslateError",
            "UnicodeWarning",
            "UserWarning",
            "ValueError",
            "Warning",
            "ZeroDivisionError",
        }

        if exc_name in builtins_exceptions:
            return "builtins"

        return None

    def update_external_links(
        self,
        external_types: set[str],
        project_root: Path,
    ) -> None:
        """
        add newly seen types to the external-link-reference file, with empty urls

        types already there are left as they are

        arguments:
            `external_types: set[str]`
                set of external type names to add
            `project_root: Path`
                project root for finding the config file
        """

        if not external_types:
            return

        config_path = project_root.joinpath(self.config.external_link_reference)

        # a file that can't be read is left alone, rather than written over
        document = tomlkit.document()
        if config_path.exists():
            try:
                document = tomlkit.parse(config_path.read_text(encoding="utf-8"))
            except (OSError, UnicodeDecodeError, TOMLKitError):
                return

        # pyproject.toml keeps meadow's tables under [tool]
        path = ["meadoc", "generate", "external-links"]
        if config_path.name == "pyproject.toml":
            path.insert(0, "tool")

        links: _TomlTable | None = document
        for key in path:
            links = _child_table(links, key) if links is not None else None
        if links is None:
            return

        new_types = sorted(external_types - {str(key) for key in links})
        if not new_types:
            return

        for type_name in new_types:
            links[type_name] = ""

        with suppress(OSError):
            _ = config_path.write_text(tomlkit.dumps(document), encoding="utf-8")


# whatever a toml table can be read as
_TomlTable = TOMLDocument | Table | OutOfOrderTableProxy


def _child_table(parent: _TomlTable, key: str) -> _TomlTable | None:
    """
    a table within a toml document or table, added if it isn't there

    arguments:
        `parent: _TomlTable`
            where the table is
        `key: str`
            the table's name

    returns: `_TomlTable | None`
        the table, or None if the key holds something that isn't a table
    """

    if key not in parent:
        # the local stubs type tomlkit.table() apart from tomlkit.items.Table
        table = cast(Table, cast(object, tomlkit.table()))
        parent[key] = table  # type: ignore[assignment]  # pyright: ignore[reportArgumentType]
        return table

    child: object = parent[key]
    if isinstance(child, (Table, OutOfOrderTableProxy)):
        return child
    return None
