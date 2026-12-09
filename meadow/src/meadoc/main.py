"""
meadow's command line

with all my heart, 2025-2026, mark joshwel <mark@joshwel.co>
SPDX-License-Identifier: 0BSD
"""

import argparse
import json
import sys
from pathlib import Path
from typing import Literal, TypedDict, cast


class FileResult(TypedDict):
    """
    what `meadoc format` did to one file

    attributes:
        `file: str`
            path to the file
        `generated: int`
            number of docstrings generated
        `updated: int`
            number of docstrings updated
        `skipped: int`
            number of docstrings skipped
        `malformed: int`
            number of malformed docstrings
    """

    file: str
    generated: int
    updated: int
    skipped: int
    malformed: int


class Issue(TypedDict):
    """
    one issue, as `meadoc check` reports it

    attributes:
        `file: str`
            path to the file
        `line: int`
            line number
        `column: int`
            column number
        `code: str`
            error code
        `message: str`
            error message
        `severity: str`
            severity level
    """

    file: str
    line: int
    column: int
    code: str
    message: str
    severity: str


from ._version import __version__  # noqa: E402
from .config import Config, line_ending_for  # noqa: E402
from .discovery import discover_python_files  # noqa: E402
from .errors import ErrorCode  # noqa: E402
from .generator import DocstringUpdater  # noqa: E402
from .markdown import MarkdownGenerator  # noqa: E402
from .validator import MDFValidator  # noqa: E402

# where the README's format half ends, for `meadoc about`
ABOUT_CUT = "<!-- meadoc about: end -->"


def create_parser() -> argparse.ArgumentParser:
    """
    meadow's argument parser

    returns: `argparse.ArgumentParser`
        configured argument parser with all subcommands
    """
    parser = argparse.ArgumentParser(
        prog="meadoc",
        description=(
            "a docstring machine based on typing information for the meadow Docstring Format"
        ),
    )

    _ = parser.add_argument(
        "--version",
        action="version",
        version=f"%(prog)s {__version__}",
    )

    subparsers = parser.add_subparsers(dest="command", help="available commands")

    # format command
    format_parser = subparsers.add_parser(
        "format",
        help="add missing docstrings, and rebuild outdated ones with --fix-malformed",
    )
    _add_common_args(format_parser)
    _ = format_parser.add_argument(
        "--fix-malformed",
        action="store_true",
        help="also rebuild docstrings that are outdated or out of order",
    )
    _ = format_parser.add_argument(
        "--custom-todoc-message",
        type=str,
        default="# TODOC: meadoc",
        help="what to write in place of each description (default: '# TODOC: meadoc')",
    )

    # check command
    check_parser = subparsers.add_parser(
        "check",
        help="report missing, malformed and outdated docstrings",
    )
    _add_common_args(check_parser)

    # generate command
    generate_parser = subparsers.add_parser(
        "generate",
        help="write a markdown api reference",
    )
    _add_common_args(generate_parser)
    _ = generate_parser.add_argument(
        "-O",
        "--output",
        type=str,
        help="file to write to (default: stdout)",
    )
    _ = generate_parser.add_argument(
        "-H",
        "--starting-header",
        type=int,
        choices=range(1, 7),
        default=None,
        metavar="N",
        help="header level of the api reference title, 1 to 6 (default: 2, or the config's)",
    )
    _ = generate_parser.add_argument(
        "--no-toc",
        action="store_true",
        help="leave out the table of contents",
    )

    # config command
    config_parser = subparsers.add_parser(
        "config",
        help="print where configuration is read from, or an example of it",
    )
    _ = config_parser.add_argument(
        "config_type",
        nargs="?",
        choices=["pyproject.toml", "meadoc.toml", ".meadoc.toml"],
        help="the file to print an example for",
    )
    _add_config_args(config_parser)

    # about command
    _ = subparsers.add_parser(
        "about",
        help="print the documentation for the meadow Docstring Format",
    )

    return parser


def _add_common_args(parser: argparse.ArgumentParser) -> None:
    """
    add the arguments format, check and generate share

    arguments:
        `parser: argparse.ArgumentParser`
            the argument parser to add arguments to
    """
    _ = parser.add_argument(
        "source",
        nargs="*",
        type=Path,
        help="files or directories to look at (default: the include patterns)",
    )
    _ = parser.add_argument(
        "--include",
        type=str,
        action="append",
        help="gitignore-style pattern of files to look at, in place of the configured ones",
    )
    _ = parser.add_argument(
        "--exclude",
        type=str,
        action="append",
        help="gitignore-style pattern of files to leave out, on top of the configured ones",
    )
    _ = parser.add_argument(
        "--ignore",
        type=str,
        action="append",
        help="comma-separated error codes or names to not report, e.g. MDW100,MDW300",
    )
    _ = parser.add_argument(
        "-n",
        "--ignore-no-docstring",
        action="store_true",
        help="don't report missing docstrings (MDW100)",
    )
    _ = parser.add_argument(
        "-o",
        "--ignore-outdated",
        action="store_true",
        help="don't report outdated docstrings (MDW3xx)",
    )
    _ = parser.add_argument(
        "-m",
        "--ignore-malformed",
        action="store_true",
        help="don't report malformed docstrings (MDW2xx)",
    )
    _ = parser.add_argument(
        "-d",
        "--disrespect-gitignore",
        action="store_true",
        help="don't leave out gitignored files",
    )
    _ = parser.add_argument(
        "-p",
        "--plumbing",
        action="store_true",
        help="print json, for scripting",
    )


def _add_config_args(parser: argparse.ArgumentParser) -> None:
    """
    add the config command's arguments

    arguments:
        `parser: argparse.ArgumentParser`
            the argument parser to add arguments to
    """
    _ = parser.add_argument(
        "--include",
        type=str,
        action="append",
        help="fill in the example's include patterns",
    )
    _ = parser.add_argument(
        "--exclude",
        type=str,
        action="append",
        help="fill in the example's exclude patterns",
    )


def _load_config(args: argparse.Namespace) -> Config:
    """
    load configuration and apply the shared command-line arguments to it

    unknown codes passed to --ignore, or in the configuration's ignore list,
    are reported on stderr

    arguments:
        `args: argparse.Namespace`
            parsed command-line arguments

    returns: `Config`
        the configuration to use
    """
    config = Config.load()

    include_patterns = cast(list[str] | None, args.include)
    exclude_patterns = cast(list[str] | None, args.exclude)
    if include_patterns:
        config.include = include_patterns
    if exclude_patterns:
        config.exclude.extend(exclude_patterns)

    for value in cast(list[str] | None, args.ignore) or []:
        config.ignore.extend(code.strip() for code in value.split(","))
    if cast(bool, args.ignore_no_docstring):
        config.ignore.append(ErrorCode.MISSING_DOCSTRING.value)
    if cast(bool, args.ignore_outdated):
        config.ignore.append(ErrorCode.OUTDATED_MDF_DOCSTRING.value)
    if cast(bool, args.ignore_malformed):
        config.ignore.append(ErrorCode.MALFORMED_MDF_DOCSTRING.value)

    _, unknown = ErrorCode.resolve(config.ignore)
    for token in unknown:
        print(f"meadoc: warning: unknown error code or name to ignore: '{token}'", file=sys.stderr)

    return config


def cmd_format(args: argparse.Namespace) -> int:
    """
    meadoc format: add missing docstrings, and fix outdated ones if asked

    arguments:
        `args: argparse.Namespace`
            parsed command-line arguments

    returns: `int`
        exit code (0 for success)
    """
    config = _load_config(args)
    sources = cast(list[Path], args.source)
    respect_gitignore_flag = not cast(bool, args.disrespect_gitignore)
    plumbing_mode = cast(bool, args.plumbing)
    fix_malformed_flag = cast(bool, args.fix_malformed)

    # discover files
    files = list(
        discover_python_files(
            sources,
            config,
            respect_gitignore=respect_gitignore_flag,
        )
    )

    if not files:
        if plumbing_mode:
            print(json.dumps({"files": [], "summary": "no files found"}))
        else:
            print("no files found")
        return 0

    # process files
    updater = DocstringUpdater(config, todoc_message=cast(str, args.custom_todoc_message))
    results: list[FileResult] = []

    for file_path in files:
        update_result = updater.update_file(file_path, fix_malformed=fix_malformed_flag)
        file_result: FileResult = {
            "file": str(file_path),
            "generated": update_result["generated"],
            "updated": update_result["updated"],
            "skipped": update_result["skipped"],
            "malformed": update_result["malformed"],
        }
        results.append(file_result)

    # output results
    if plumbing_mode:
        print(json.dumps({"files": results}))
    else:
        for result in results:
            file_str = result["file"]
            parts: list[str] = []
            if result["generated"]:
                parts.append(f"generated {result['generated']} new docstring(s)")
            if result["updated"]:
                parts.append(f"updated {result['updated']} docstring(s)")
            if result["skipped"]:
                parts.append(f"skipped {result['skipped']} docstring(s)")
            if result["malformed"]:
                parts.append(f"found {result['malformed']} malformed docstring(s)")

            if parts:
                print(f"{file_str}: {', '.join(parts)}")

        # print summary
        total_generated = sum(r["generated"] for r in results)
        total_updated = sum(r["updated"] for r in results)
        total_skipped = sum(r["skipped"] for r in results)
        total_malformed = sum(r["malformed"] for r in results)

        summary_parts: list[str] = []
        if total_generated:
            summary_parts.append(f"{total_generated} generated")
        if total_updated:
            summary_parts.append(f"{total_updated} updated")
        if total_skipped:
            summary_parts.append(f"{total_skipped} skipped")
        if total_malformed:
            summary_parts.append(f"{total_malformed} malformed")

        if summary_parts:
            print(f"{', '.join(summary_parts)}")
        else:
            print("no changes needed")

    return 0


def cmd_check(args: argparse.Namespace) -> int:
    """
    meadoc check: report docstring issues

    arguments:
        `args: argparse.Namespace`
            parsed command-line arguments

    returns: `int`
        exit code, 0 if no issues were found, else 1
    """
    config = _load_config(args)
    sources = cast(list[Path], args.source)
    respect_gitignore_flag = not cast(bool, args.disrespect_gitignore)
    plumbing_mode = cast(bool, args.plumbing)

    # discover files
    files = list(
        discover_python_files(
            sources,
            config,
            respect_gitignore=respect_gitignore_flag,
        )
    )

    if not files:
        if plumbing_mode:
            print(json.dumps({"files": [], "issues": [], "summary": "no files found"}))
        else:
            print("no files found")
        return 0

    # validate files
    validator = MDFValidator(config)
    all_issues: list[Issue] = []

    for file_path in files:
        diagnostics = validator.validate_file(file_path)

        for diag in diagnostics:
            issue: Issue = {
                "file": str(file_path),
                "line": diag.line,
                "column": diag.column,
                "code": diag.code.value,
                "message": diag.message,
                "severity": diag.severity.name if diag.severity else "ERROR",
            }
            all_issues.append(issue)

    # output results
    if plumbing_mode:
        print(json.dumps({"files": [str(f) for f in files], "issues": all_issues}))
    else:
        for issue in all_issues:
            msg = (
                f"{issue['file']}:{issue['line']}:{issue['column']}:"
                f" {issue['code']}: {issue['message']}"
            )
            print(msg)

        # print summary
        error_count = sum(1 for i in all_issues if i["severity"] == "ERROR")
        warning_count = sum(1 for i in all_issues if i["severity"] == "WARNING")
        info_count = sum(1 for i in all_issues if i["severity"] == "INFO")

        if error_count or warning_count or info_count:
            parts: list[str] = []
            if error_count:
                parts.append(f"{error_count} error(s)")
            if warning_count:
                parts.append(f"{warning_count} warning(s)")
            if info_count:
                parts.append(f"{info_count} info")
            print(f"{', '.join(parts)}")
        else:
            print("success - no issues found")

    return 1 if all_issues else 0


def _write_markdown(path: Path, markdown: str, line_ending: str) -> None:
    """
    write generated markdown to a file

    arguments:
        `path: Path`
            file to write
        `markdown: str`
            the markdown, with lf line endings
        `line_ending: str`
            the generate line-ending setting. "auto" follows the file being
            written over, if there is one
    """

    existing: str | None = None
    if path.is_file():
        try:
            with path.open(encoding="utf-8", newline="") as file:
                existing = file.read()
        except (OSError, UnicodeDecodeError):
            existing = None

    ending = line_ending_for(line_ending, existing)
    with path.open("w", encoding="utf-8", newline="") as file:
        _ = file.write(markdown.replace("\n", ending))


def cmd_generate(args: argparse.Namespace) -> int:
    """
    meadoc generate: write a markdown api reference

    arguments:
        `args: argparse.Namespace`
            parsed command-line arguments

    returns: `int`
        exit code (0 for success)
    """
    config = _load_config(args)
    sources = cast(list[Path], args.source)
    respect_gitignore_flag = not cast(bool, args.disrespect_gitignore)
    plumbing_mode = cast(bool, args.plumbing)
    output_path_str = cast(str | None, args.output)
    starting_header = cast(Literal[1, 2, 3, 4, 5, 6] | None, args.starting_header)
    no_toc = cast(bool, args.no_toc)

    # command line arguments win over the configuration
    if starting_header is not None:
        config.generate.starting_header_level = starting_header
    if no_toc:
        config.generate.include_toc = False

    # discover files
    files = list(
        discover_python_files(
            sources,
            config,
            respect_gitignore=respect_gitignore_flag,
        )
    )

    if not files:
        if plumbing_mode:
            print(json.dumps({"files": [], "markdown": "", "summary": "no files found"}))
        else:
            print("no files found")
        return 0

    # generate markdown
    generator = MarkdownGenerator(config.generate)
    base_path = config.root
    markdown = generator.generate_for_files(files, base_path)

    # collect and update external links
    external_types = generator.collect_external_types(files)
    if external_types:
        generator.update_external_links(external_types, base_path)

    # output results
    if plumbing_mode:
        print(json.dumps({"files": [str(f) for f in files], "markdown": markdown}))
    elif output_path_str:
        output_path = Path(output_path_str)
        _write_markdown(output_path, markdown, config.generate.line_ending)
        print(f"generated markdown written to {output_path_str}")
        print(f"\nprocessed {len(files)} file(s)")
    else:
        print(markdown)
        print(f"\nprocessed {len(files)} file(s)")

    return 0


def cmd_config(args: argparse.Namespace) -> int:
    """
    meadoc config: print where configuration is read from, or an example of it

    arguments:
        `args: argparse.Namespace`
            parsed command-line arguments

    returns: `int`
        exit code (0 for success)
    """
    config = Config.default()

    # update from args
    include_patterns = cast(list[str] | None, args.include)
    exclude_patterns = cast(list[str] | None, args.exclude)
    config_type = cast(str | None, args.config_type)

    if include_patterns:
        config.include = include_patterns
    if exclude_patterns:
        config.exclude = exclude_patterns

    if config_type == "pyproject.toml":
        print(config.to_example_toml("tool.meadoc"))
    elif config_type in ("meadoc.toml", ".meadoc.toml"):
        print(config.to_example_toml("meadoc"))
    else:
        # print general config documentation
        print(
            "\n".join(
                [
                    "meadoc reads its configuration from the project root: the nearest",
                    "directory, at or above the current one, with any of these in it.",
                    "the first one there is used:",
                    "",
                    "  1. .meadoc.toml",
                    "  2. meadoc.toml",
                    "  3. pyproject.toml, using [tool.meadoc]",
                    "",
                    "the [meadoc.format] keys fall back to ruff's own settings.",
                    "",
                    "run 'meadoc config meadoc.toml' or 'meadoc config pyproject.toml'",
                    "for an example configuration with every key",
                ]
            )
        )

    return 0


def cmd_about(_args: argparse.Namespace) -> int:
    """
    meadoc about: print the documentation for the format

    that's the first half of meadow's README, bundled with the package

    arguments:
        `_args: argparse.Namespace`
            parsed command-line arguments, unused

    returns: `int`
        exit code, always 0
    """

    readme_paths = [
        # bundled with the package
        Path(__file__).parent.joinpath("README.md"),
        # running from the repository
        Path(__file__).parent.parent.parent.joinpath("README.md"),
    ]

    for readme_path in readme_paths:
        try:
            readme = readme_path.read_text(encoding="utf-8")
        except (OSError, UnicodeDecodeError):
            continue

        # the second half is about meadoc itself
        print(readme.split(ABOUT_CUT, 1)[0].rstrip())
        return 0

    print(
        "\n\n".join(
            [
                "the meadow Docstring Format",
                "a plaintext-first docstring format for python",
                "see https://github.com/markjoshwel/python/tree/main/meadow for its documentation",
            ]
        )
    )
    return 0


def main(args: list[str] | None = None) -> int:
    """
    meadow's entry point

    arguments:
        `args: list[str] | None = None`
            command-line arguments (defaults to sys.argv if None)

    returns: `int`
        exit code (0 for success)
    """
    parser = create_parser()
    parsed_args = parser.parse_args(args)

    command = cast(str | None, parsed_args.command)
    if not command:
        parser.print_help()
        return 0

    commands = {
        "format": cmd_format,
        "check": cmd_check,
        "generate": cmd_generate,
        "config": cmd_config,
        "about": cmd_about,
    }

    command_func = commands.get(command)
    if command_func:
        return command_func(parsed_args)

    parser.print_help()
    return 1


if __name__ == "__main__":
    sys.exit(main())
