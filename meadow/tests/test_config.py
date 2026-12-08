"""
tests for the configuration

with all my heart, 2024-2025, mark joshwel <mark@joshwel.co>
SPDX-License-Identifier: 0BSD
"""

from pathlib import Path

from meadoc.config import Config, FormatConfig, GenerateConfig


class TestConfig:
    def test_default_config(self) -> None:
        config = Config.default()

        assert isinstance(config.include, list)
        assert isinstance(config.exclude, list)
        assert config.respect_gitignore is True
        assert config.multi_line_summary_on_line in (1, 2)
        assert config.module_docstrings is False

    def test_format_config_defaults(self) -> None:
        fmt = FormatConfig()

        assert fmt.line_ending == "auto"
        assert fmt.indent_width == 4
        assert fmt.indent_style == "space"
        assert fmt.indent() == "    "

    def test_generate_config_defaults(self) -> None:
        gen = GenerateConfig()

        assert gen.line_ending == "auto"
        assert gen.indent_width == 2
        assert gen.indent_style == "space"
        assert gen.indent() == "  "
        assert isinstance(gen.external_links, dict)

    def test_config_to_example_toml(self) -> None:
        config = Config.default()
        toml = config.to_example_toml("meadoc")

        assert "[meadoc]" in toml
        assert "include" in toml
        assert "exclude" in toml
        assert "[meadoc.format]" in toml
        assert "[meadoc.generate]" in toml

    def test_config_to_example_toml_pyproject(self) -> None:
        config = Config.default()
        toml = config.to_example_toml("tool.meadoc")

        assert "[tool.meadoc]" in toml
        assert "[tool.meadoc.format]" in toml


class TestConfigLoading:
    def test_load_returns_config(self, tmp_path: Path) -> None:
        config = Config.load(tmp_path)
        assert isinstance(config, Config)

    def test_load_with_no_config_files(self, tmp_path: Path) -> None:
        config = Config.load(tmp_path)
        # should return defaults
        assert len(config.exclude) > 0


class TestNewKeys:
    def test_ignore_and_small_function_lines(self, tmp_path: Path) -> None:
        _ = tmp_path.joinpath("meadoc.toml").write_text(
            '[meadoc]\nignore = ["MDW100", "missingReturnsSection"]\nsmall-function-lines = 4\n'
        )
        config = Config.load(tmp_path)
        assert config.ignore == ["MDW100", "missingReturnsSection"]
        assert config.small_function_lines == 4

    def test_module_docstrings_in_either_place(self, tmp_path: Path) -> None:
        _ = tmp_path.joinpath("meadoc.toml").write_text("[meadoc.format]\nmodule-docstrings = true\n")
        assert Config.load(tmp_path).module_docstrings is True

        _ = tmp_path.joinpath("meadoc.toml").write_text(
            "[meadoc]\nmodule-docstrings = false\n[meadoc.format]\nmodule-docstrings = true\n"
        )
        assert Config.load(tmp_path).module_docstrings is False

    def test_found_from_a_subdirectory(self, tmp_path: Path) -> None:
        _ = tmp_path.joinpath("pyproject.toml").write_text("[tool.meadoc]\nsmall-function-lines = 3\n")
        nested = tmp_path.joinpath("src/pkg")
        nested.mkdir(parents=True)

        config = Config.load(nested)
        assert config.small_function_lines == 3
        assert config.root == tmp_path.resolve()

    def test_nearest_pyproject_is_the_root_even_without_a_table(self, tmp_path: Path) -> None:
        _ = tmp_path.joinpath("meadoc.toml").write_text("[meadoc]\nsmall-function-lines = 7\n")
        nested = tmp_path.joinpath("sub")
        nested.mkdir()
        _ = nested.joinpath("pyproject.toml").write_text("[tool.ruff]\nline-length = 100\n")

        config = Config.load(nested)
        assert config.small_function_lines == 0
        assert config.root == nested.resolve()


def write(path: Path, content: str) -> None:
    _ = path.write_text(content, encoding="utf-8")


class TestRuffFallback:
    def test_takes_ruffs_settings(self, tmp_path: Path) -> None:
        write(
            tmp_path.joinpath("pyproject.toml"),
            '[tool.ruff]\nindent-width = 2\n\n[tool.ruff.format]\nindent-style = "tab"\n'
            'line-ending = "cr-lf"\n',
        )
        config = Config.load(tmp_path)
        assert config.format.indent_width == 2
        assert config.format.indent_style == "tab"
        assert config.format.line_ending == "cr-lf"

    def test_meadocs_own_settings_win(self, tmp_path: Path) -> None:
        write(
            tmp_path.joinpath("pyproject.toml"),
            "[tool.ruff]\nindent-width = 2\n\n[tool.meadoc.format]\nindent-width = 8\n",
        )
        assert Config.load(tmp_path).format.indent_width == 8

    def test_ruff_toml_comes_before_pyproject(self, tmp_path: Path) -> None:
        write(tmp_path.joinpath("ruff.toml"), "indent-width = 3\n")
        write(tmp_path.joinpath("pyproject.toml"), "[tool.ruff]\nindent-width = 2\n")
        assert Config.load(tmp_path).format.indent_width == 3

    def test_unreadable_ruff_config_is_passed_over(self, tmp_path: Path) -> None:
        write(tmp_path.joinpath("ruff.toml"), "indent-width = = 3\n")
        write(tmp_path.joinpath("meadoc.toml"), "[meadoc]\n")
        assert Config.load(tmp_path).format.indent_width == 4


class TestGenerateKeys:
    def test_header_level_and_toc_are_read(self, tmp_path: Path) -> None:
        write(
            tmp_path.joinpath("meadoc.toml"),
            "[meadoc.generate]\nstarting-header-level = 3\ninclude-toc = false\n",
        )
        config = Config.load(tmp_path)
        assert config.generate.starting_header_level == 3
        assert config.generate.include_toc is False

    def test_empty_line_ending_means_auto(self, tmp_path: Path) -> None:
        write(tmp_path.joinpath("meadoc.toml"), '[meadoc.generate]\nline-ending = ""\n')
        assert Config.load(tmp_path).generate.line_ending == "auto"

    def test_summary_line_under_format_is_still_read(self, tmp_path: Path) -> None:
        write(tmp_path.joinpath("meadoc.toml"), "[meadoc.format]\nmulti-line-summary-on-line = 1\n")
        assert Config.load(tmp_path).multi_line_summary_on_line == 1
