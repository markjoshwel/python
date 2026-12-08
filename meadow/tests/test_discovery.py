"""
tests for finding python files

with all my heart, 2024-2025, mark joshwel <mark@joshwel.co>
SPDX-License-Identifier: 0BSD
"""

from pathlib import Path

import pytest

from meadoc.config import Config
from meadoc.discovery import discover_python_files


class TestDiscoverPythonFiles:
    def test_discover_single_file(self, tmp_path: Path) -> None:
        py_file = tmp_path.joinpath("test.py")
        py_file.write_text("# test")

        config = Config.default()
        files = list(discover_python_files([py_file], config))

        assert len(files) == 1
        assert files[0] == py_file.resolve()

    def test_discover_from_directory(self, tmp_path: Path) -> None:
        # create some python files
        tmp_path.joinpath("a.py").write_text("# a")
        tmp_path.joinpath("b.py").write_text("# b")

        # create a subdirectory with more files
        subdir = tmp_path.joinpath("subdir")
        subdir.mkdir()
        subdir.joinpath("c.py").write_text("# c")

        config = Config.default()
        config.include = ["**/*.py"]
        config.exclude = []

        files = list(discover_python_files([tmp_path], config))

        assert len(files) == 3

    def test_respect_exclude_patterns(self, tmp_path: Path) -> None:
        tmp_path.joinpath("include.py").write_text("# include")
        tmp_path.joinpath("exclude.py").write_text("# exclude")

        config = Config.default()
        config.include = ["**/*.py"]
        config.exclude = ["exclude.py"]

        files = list(discover_python_files([tmp_path], config))

        assert len(files) == 1
        assert "include.py" in str(files[0])

    def test_ignore_non_python_files(self, tmp_path: Path) -> None:
        tmp_path.joinpath("script.py").write_text("# python")
        tmp_path.joinpath("readme.md").write_text("# markdown")
        tmp_path.joinpath("data.txt").write_text("text")

        config = Config.default()
        config.include = ["**/*.py"]
        config.exclude = []

        files = list(discover_python_files([tmp_path], config))

        assert len(files) == 1
        assert files[0].name == "script.py"

    def test_named_directory_ignores_include_patterns(self, tmp_path: Path) -> None:
        """a directory given on the command line is searched in full"""
        load = tmp_path.joinpath("load")
        load.mkdir()
        load.joinpath("run.py").write_text("# run")

        config = Config.default()
        config.root = tmp_path
        config.include = ["src/**/*.py"]

        files = list(discover_python_files([load], config, respect_gitignore=False))

        assert [f.name for f in files] == ["run.py"]

    def test_no_sources_uses_include_patterns(
        self, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
    ) -> None:
        """with no sources, include patterns relative to the config's directory apply"""
        tmp_path.joinpath("src").mkdir()
        tmp_path.joinpath("src/a.py").write_text("# a")
        tmp_path.joinpath("other.py").write_text("# other")
        monkeypatch.chdir(tmp_path)

        config = Config.default()
        config.root = tmp_path
        config.include = ["src/**/*.py"]

        files = list(discover_python_files([], config, respect_gitignore=False))

        assert [f.name for f in files] == ["a.py"]
