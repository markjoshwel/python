"""
tests for the command-line interface

with all my heart, 2025-2026, mark joshwel <mark@joshwel.co>
SPDX-License-Identifier: 0BSD
"""

from pathlib import Path

import pytest

from meadoc.main import main

UNDOCUMENTED = "def add(a: int) -> int:\n    total = a\n    return total\n"


@pytest.fixture
def project(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Path:
    _ = tmp_path.joinpath("meadoc.toml").write_text("[meadoc]\n")
    _ = tmp_path.joinpath("sample.py").write_text(UNDOCUMENTED)
    monkeypatch.chdir(tmp_path)
    return tmp_path


def test_check_exits_1_on_warnings(project: Path) -> None:
    assert main(["check", "-d"]) == 1


def test_check_exits_0_when_ignored(project: Path) -> None:
    assert main(["check", "-d", "-n"]) == 0
    assert main(["check", "-d", "--ignore", "MDW100"]) == 0


def test_small_function_lines_from_config(project: Path) -> None:
    _ = project.joinpath("meadoc.toml").write_text("[meadoc]\nsmall-function-lines = 2\n")
    assert main(["check", "-d"]) == 0


def test_unknown_ignore_code_warns(project: Path, capsys: pytest.CaptureFixture[str]) -> None:
    _ = main(["check", "-d", "--ignore", "MDW999"])
    assert "unknown error code or name to ignore: 'MDW999'" in capsys.readouterr().err


def test_about_prints_only_the_format(capsys: pytest.CaptureFixture[str]) -> None:
    assert main(["about"]) == 0
    printed = capsys.readouterr().out
    assert "## the format" in printed
    assert "# The meadoc Docstring Machine" not in printed


DOCUMENTED = '''def add(a: int) -> int:
    """
    adds

    arguments:
        `a: int`
            a number

    returns: `int`
        the sum
    """
    return a
'''


def test_generate_follows_its_layout_keys(project: Path) -> None:
    _ = project.joinpath("sample.py").write_text(DOCUMENTED)
    _ = project.joinpath("meadoc.toml").write_text(
        '[meadoc.generate]\nindent-width = 4\nline-ending = "cr-lf"\ninclude-toc = false\n'
    )
    assert main(["generate", "-O", "out.md"]) == 0

    written = project.joinpath("out.md").read_bytes()
    assert written.count(b"\n") == written.count(b"\r\n")
    assert b"    - `a: int`  \r\n      a number" in written
    assert b"table of contents" not in written
