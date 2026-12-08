"""
tests for libsightseeing
  with all my heart, 2025-2026, mark joshwel <mark@joshwel.co>
  SPDX-License-Identifier: Unlicense OR 0BSD
"""

from pathlib import Path

import pytest

import libsightseeing
from libsightseeing import find_files, find_project_root


def make(root: Path, *paths: str, content: str = "x") -> None:
    for path in paths:
        target = root.joinpath(path)
        target.parent.mkdir(parents=True, exist_ok=True)
        _ = target.write_text(content, encoding="utf-8")


def names(root: Path, files: list[Path]) -> list[str]:
    return [file.relative_to(root.resolve()).as_posix() for file in files]


class TestFindProjectRoot:
    def test_finds_nearest_marker(self, tmp_path: Path) -> None:
        make(tmp_path, "pyproject.toml", "sub/deeper/file.py")
        assert find_project_root(tmp_path.joinpath("sub/deeper")) == tmp_path.resolve()

    def test_starts_from_a_files_directory(self, tmp_path: Path) -> None:
        make(tmp_path, "pyproject.toml", "sub/file.py")
        assert find_project_root(tmp_path.joinpath("sub/file.py")) == tmp_path.resolve()

    def test_custom_markers(self, tmp_path: Path) -> None:
        make(tmp_path, "meadoc.toml", "sub/pyproject.toml")
        found = find_project_root(tmp_path.joinpath("sub"), markers=["meadoc.toml"])
        assert found == tmp_path.resolve()

    def test_none_when_nothing_found(self, tmp_path: Path) -> None:
        assert find_project_root(tmp_path, markers=["no-such-marker-anywhere"]) is None


class TestPatterns:
    def test_every_file_without_include(self, tmp_path: Path) -> None:
        make(tmp_path, "a.py", "b.md", "sub/c.py")
        assert names(tmp_path, find_files(tmp_path)) == ["a.py", "b.md", "sub/c.py"]

    def test_unanchored_include_matches_anywhere(self, tmp_path: Path) -> None:
        make(tmp_path, "a.py", "b.md", "sub/c.py")
        assert names(tmp_path, find_files(tmp_path, include=["*.py"])) == ["a.py", "sub/c.py"]

    def test_globstar_include(self, tmp_path: Path) -> None:
        make(tmp_path, "top.py", "src/a.py", "src/pkg/b.py")
        found = find_files(tmp_path, include=["src/**/*.py"])
        assert names(tmp_path, found) == ["src/a.py", "src/pkg/b.py"]

    def test_anchored_star_does_not_cross_directories(self, tmp_path: Path) -> None:
        make(tmp_path, "src/a.py", "src/pkg/b.py")
        assert names(tmp_path, find_files(tmp_path, include=["src/*.py"])) == ["src/a.py"]

    def test_default_exclude(self, tmp_path: Path) -> None:
        make(tmp_path, "main.py", ".venv/lib/site.py", ".git/hooks/hook.py")
        assert names(tmp_path, find_files(tmp_path, include=["*.py"])) == ["main.py"]

    def test_explicit_exclude_replaces_default(self, tmp_path: Path) -> None:
        make(tmp_path, "main.py", "build/out.py", ".venv/site.py")
        found = find_files(tmp_path, include=["*.py"], exclude=["build"])
        assert names(tmp_path, found) == [".venv/site.py", "main.py"]

    def test_missing_root(self, tmp_path: Path) -> None:
        assert find_files(tmp_path.joinpath("nope")) == []


class TestGitignore:
    def test_root_gitignore(self, tmp_path: Path) -> None:
        make(tmp_path, "main.py", "ignored.py")
        make(tmp_path, ".gitignore", content="ignored.py\n")
        assert names(tmp_path, find_files(tmp_path, include=["*.py"])) == ["main.py"]

    def test_respect_gitignore_off(self, tmp_path: Path) -> None:
        make(tmp_path, "main.py", "ignored.py")
        make(tmp_path, ".gitignore", content="ignored.py\n")
        found = find_files(tmp_path, include=["*.py"], respect_gitignore=False)
        assert names(tmp_path, found) == ["ignored.py", "main.py"]

    def test_nested_gitignore_applies_below_it(self, tmp_path: Path) -> None:
        make(tmp_path, "secret.py", "sub/secret.py", "sub/kept.py")
        make(tmp_path, "sub/.gitignore", content="secret.py\n")
        found = find_files(tmp_path, include=["*.py"])
        assert names(tmp_path, found) == ["secret.py", "sub/kept.py"]

    def test_negation_in_the_same_file(self, tmp_path: Path) -> None:
        make(tmp_path, "a.py", "keep.py")
        make(tmp_path, ".gitignore", content="*.py\n!keep.py\n")
        assert names(tmp_path, find_files(tmp_path, include=["*.py"])) == ["keep.py"]

    def test_deeper_negation_wins(self, tmp_path: Path) -> None:
        make(tmp_path, "sub/keep.gen.py", "sub/drop.gen.py")
        make(tmp_path, ".gitignore", content="*.gen.py\n")
        make(tmp_path, "sub/.gitignore", content="!keep.gen.py\n")
        assert names(tmp_path, find_files(tmp_path, include=["*.py"])) == ["sub/keep.gen.py"]

    def test_ignored_directory(self, tmp_path: Path) -> None:
        make(tmp_path, "main.py", "generated/out.py")
        make(tmp_path, ".gitignore", content="generated/\n")
        assert names(tmp_path, find_files(tmp_path, include=["*.py"])) == ["main.py"]

    def test_comments_and_blank_lines(self, tmp_path: Path) -> None:
        make(tmp_path, "main.py", "ignored.py")
        make(tmp_path, ".gitignore", content="# a comment\n\nignored.py\n")
        assert names(tmp_path, find_files(tmp_path, include=["*.py"])) == ["main.py"]

    def test_unreadable_gitignore_is_skipped(self, tmp_path: Path) -> None:
        make(tmp_path, "main.py")
        _ = tmp_path.joinpath(".gitignore").write_bytes(b"\xff\xfe\xfa")
        tmp_path.joinpath("sub/.gitignore").mkdir(parents=True)
        assert names(tmp_path, find_files(tmp_path, include=["*.py"])) == ["main.py"]

    def test_parent_gitignore_up_to_the_repository_root(self, tmp_path: Path) -> None:
        tmp_path.joinpath(".git").mkdir()
        make(tmp_path, "load/run.py", "load/generated/out.py")
        make(tmp_path, ".gitignore", content="generated/\n")
        found = find_files(tmp_path.joinpath("load"), include=["*.py"])
        assert names(tmp_path.joinpath("load"), found) == ["run.py"]

    def test_gitignore_outside_the_repository_is_not_read(self, tmp_path: Path) -> None:
        make(tmp_path, ".gitignore", content="*.py\n")
        tmp_path.joinpath("repository/.git").mkdir(parents=True)
        make(tmp_path, "repository/main.py")
        found = find_files(tmp_path.joinpath("repository"), include=["*.py"])
        assert names(tmp_path.joinpath("repository"), found) == ["main.py"]

    def test_info_exclude_loses_to_gitignore(self, tmp_path: Path) -> None:
        make(tmp_path, "a.py", "b.py", "c.py")
        make(tmp_path, ".git/info/exclude", content="a.py\nb.py\n")
        make(tmp_path, ".gitignore", content="!b.py\n")
        assert names(tmp_path, find_files(tmp_path, include=["*.py"])) == ["b.py", "c.py"]

    def test_excluded_directories_are_not_walked(
        self, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
    ) -> None:
        make(tmp_path, "main.py", "node_modules/pkg/x.py")
        read: list[Path] = []
        original = libsightseeing._read_rules  # pyright: ignore[reportPrivateUsage]

        def recording(directory: Path, rules: Path, gitignores: list[tuple[Path, object]]) -> None:
            read.append(directory)
            original(directory, rules, gitignores)  # pyright: ignore[reportArgumentType]

        monkeypatch.setattr(libsightseeing, "_read_rules", recording)
        found = find_files(tmp_path, include=["*.py"], exclude=["node_modules"])

        assert names(tmp_path, found) == ["main.py"]
        assert not any("node_modules" in directory.parts for directory in read)
