"""
tests for writing docstrings into source files

with all my heart, 2025-2026, mark joshwel <mark@joshwel.co>
SPDX-License-Identifier: 0BSD
"""

from pathlib import Path

from meadoc.config import Config
from meadoc.generator import DocstringUpdater
from meadoc.validator import MDFValidator


class TestDocstringUpdater:
    def test_update_file_writes_generated_docstring(self, tmp_path: Path) -> None:
        source_path = tmp_path.joinpath("sample.py")
        source_path.write_text(
            "def add(a: int, b: int) -> int:\n"
            "    return a + b\n",
            encoding="utf-8",
        )

        result = DocstringUpdater(Config.default()).update_file(source_path)

        source = source_path.read_text(encoding="utf-8")
        assert result["generated"] == 1
        assert "    add implementation" in source
        assert "    arguments:" in source
        assert "    returns: `int`" in source
        assert "    return a + b" in source

    def test_update_file_writes_multiple_docstrings_in_source_order(
        self,
        tmp_path: Path,
    ) -> None:
        source_path = tmp_path.joinpath("sample.py")
        source_path.write_text(
            "def first(value: str) -> str:\n"
            "    return value\n"
            "\n"
            "def second(count: int) -> int:\n"
            "    return count\n",
            encoding="utf-8",
        )

        result = DocstringUpdater(Config.default()).update_file(source_path)

        source = source_path.read_text(encoding="utf-8")
        assert result["generated"] == 2
        assert source.index("first implementation") < source.index("second implementation")
        assert source.count('"""') == 4

    def test_update_file_replaces_existing_docstring_when_fixing(
        self,
        tmp_path: Path,
    ) -> None:
        source_path = tmp_path.joinpath("sample.py")
        source_path.write_text(
            "def add(a: int, b: int) -> int:\n"
            "    \"\"\"add two values\"\"\"\n"
            "    return a + b\n",
            encoding="utf-8",
        )

        result = DocstringUpdater(Config.default()).update_file(
            source_path,
            fix_malformed=True,
        )

        source = source_path.read_text(encoding="utf-8")
        assert result["updated"] == 1
        assert "add two values" in source
        assert "    arguments:" in source
        assert "    returns: `int`" in source


def _format(tmp_path: Path, source: str, fix: bool = True) -> str:
    path = tmp_path.joinpath("sample.py")
    _ = path.write_text(source, encoding="utf-8")
    _ = DocstringUpdater(Config.default()).update_file(path, fix_malformed=fix)
    return path.read_text(encoding="utf-8")


class TestRebuilding:
    def test_keeps_written_descriptions_and_sections(self, tmp_path: Path) -> None:
        source = (
            "def scale(value: float, factor: int = 2) -> float:\n"
            '    """\n'
            "    scales a value\n"
            "\n"
            "    some body text\n"
            "\n"
            "    arguments:\n"
            "        `value: int`\n"
            "            the value to scale\n"
            "\n"
            "    raises: `ValueError`\n"
            "        when factor is zero\n"
            "\n"
            "    returns: `int`\n"
            "        the scaled value\n"
            '    """\n'
            "    return value * factor\n"
        )
        result = _format(tmp_path, source)

        assert "`value: float`\n            the value to scale" in result
        assert "`factor: int = 2`\n            # TODOC: meadoc" in result
        assert "some body text" in result
        assert "raises: `ValueError`\n        when factor is zero" in result
        assert "returns: `float`\n        the scaled value" in result

    def test_compliant_docstrings_are_left_alone(self, tmp_path: Path) -> None:
        source = (
            "def show(a: int) -> None:\n"
            '    """\n'
            "    shows a\n"
            "\n"
            "    arguments:\n"
            "        `a: int`\n"
            "            thing to show\n"
            '    """\n'
            "    print(a)\n"
        )
        assert _format(tmp_path, source) == source

    def test_no_returns_for_none_or_classes(self, tmp_path: Path) -> None:
        source = (
            "class Cake:\n"
            "    name: str\n"
            "\n"
            "\n"
            "def show(a: int) -> None:\n"
            "    print(a)\n"
        )
        result = _format(tmp_path, source)

        assert "attributes:\n        `name: str`" in result
        assert "returns:" not in result

    def test_format_then_check_is_clean(self, tmp_path: Path) -> None:
        source = (
            "from collections.abc import Iterator\n"
            "\n"
            "\n"
            "class Cake:\n"
            "    name: str\n"
            "\n"
            "    def slice(self, count: int, *rest: int) -> list[int]:\n"
            "        return [count]\n"
            "\n"
            "\n"
            "def count(n: int) -> Iterator[int]:\n"
            "    yield from range(n)\n"
        )
        path = tmp_path.joinpath("sample.py")
        _ = path.write_text(source, encoding="utf-8")
        _ = DocstringUpdater(Config.default()).update_file(path)

        assert list(MDFValidator(Config.default()).validate_file(path)) == []


class TestPreambleLine:
    FIRST = (
        "def reset() -> None:\n"
        '    """forgets everything\n'
        "\n"
        "    and then some\n"
        '    """\n'
    )
    SECOND = (
        "def reset() -> None:\n"
        '    """\n'
        "    forgets everything\n"
        "\n"
        "    and then some\n"
        '    """\n'
    )

    def test_moves_preamble_to_the_second_line(self, tmp_path: Path) -> None:
        assert _format(tmp_path, self.FIRST) == self.SECOND

    def test_moves_preamble_to_the_first_line(self, tmp_path: Path) -> None:
        path = tmp_path.joinpath("sample.py")
        _ = path.write_text(self.SECOND, encoding="utf-8")
        config = Config.default()
        config.multi_line_summary_on_line = 1
        _ = DocstringUpdater(config).update_file(path, fix_malformed=True)
        assert path.read_text(encoding="utf-8") == self.FIRST

    def test_left_alone_without_fix_malformed(self, tmp_path: Path) -> None:
        assert _format(tmp_path, self.FIRST, fix=False) == self.FIRST


class TestLayout:
    SOURCE = "def add(a: int) -> int:\n    return a\n"

    def test_keeps_crlf_line_endings(self, tmp_path: Path) -> None:
        path = tmp_path.joinpath("sample.py")
        _ = path.write_bytes(self.SOURCE.replace("\n", "\r\n").encode())
        _ = DocstringUpdater(Config.default()).update_file(path)
        written = path.read_bytes()
        assert b'"""' in written
        assert written.count(b"\n") == written.count(b"\r\n")

    def test_forced_line_ending(self, tmp_path: Path) -> None:
        path = tmp_path.joinpath("sample.py")
        _ = path.write_bytes(self.SOURCE.encode())
        config = Config.default()
        config.format.line_ending = "cr-lf"
        _ = DocstringUpdater(config).update_file(path)
        written = path.read_bytes()
        assert written.count(b"\n") == written.count(b"\r\n")

    def test_tab_indentation(self, tmp_path: Path) -> None:
        path = tmp_path.joinpath("sample.py")
        _ = path.write_text(self.SOURCE, encoding="utf-8")
        config = Config.default()
        config.format.indent_style = "tab"
        _ = DocstringUpdater(config).update_file(path)
        assert "    \t`a: int`\n    \t\t# TODOC: meadoc\n" in path.read_text(encoding="utf-8")
