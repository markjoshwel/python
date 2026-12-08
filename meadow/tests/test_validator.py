"""
tests for checking docstrings against code

with all my heart, 2025-2026, mark joshwel <mark@joshwel.co>
SPDX-License-Identifier: 0BSD
"""

from pathlib import Path
from textwrap import dedent

from meadoc.config import Config
from meadoc.validator import MDFValidator


def check(tmp_path: Path, source: str, config: Config | None = None) -> list[tuple[str, int]]:
    """
    run the validator over a snippet of source

    arguments:
        `tmp_path: Path`
            directory to write the snippet into
        `source: str`
            python source, dedented before writing
        `config: Config | None = None`
            configuration to validate with

    returns: `list[tuple[str, int]]`
        (code, line) of every diagnostic
    """
    path = tmp_path.joinpath("snippet.py")
    _ = path.write_text(dedent(source).lstrip("\n"), encoding="utf-8")
    return [
        (d.code.value, d.line) for d in MDFValidator(config or Config.default()).validate_file(path)
    ]


def codes(tmp_path: Path, source: str, config: Config | None = None) -> list[str]:
    return [code for code, _ in check(tmp_path, source, config)]


class TestSmallFunctions:
    def test_bare_small_function_allowed(self, tmp_path: Path) -> None:
        config = Config.default()
        config.small_function_lines = 2
        source = """
            def add(a: int, b: int) -> int:
                return a + b
        """
        assert codes(tmp_path, source, config) == []

    def test_bare_large_function_still_flagged(self, tmp_path: Path) -> None:
        config = Config.default()
        config.small_function_lines = 2
        source = """
            def add(a: int, b: int) -> int:
                total = a
                total += b
                return total
        """
        assert codes(tmp_path, source, config) == ["MDW100"]

    def test_off_by_default(self, tmp_path: Path) -> None:
        source = """
            def add(a: int, b: int) -> int:
                return a + b
        """
        assert codes(tmp_path, source) == ["MDW100"]

    def test_small_function_may_be_preamble_only(self, tmp_path: Path) -> None:
        config = Config.default()
        config.small_function_lines = 2
        source = '''
            def add(a: int, b: int) -> int:
                """adds two numbers"""
                return a + b
        '''
        assert codes(tmp_path, source, config) == []

    def test_small_function_with_a_section_must_be_whole(self, tmp_path: Path) -> None:
        config = Config.default()
        config.small_function_lines = 2
        source = '''
            def add(a: int, b: int) -> int:
                """
                adds two numbers

                returns: `int`
                    the sum
                """
                return a + b
        '''
        assert codes(tmp_path, source, config) == ["MDW323"]

    def test_blank_lines_and_comments_do_not_count(self, tmp_path: Path) -> None:
        config = Config.default()
        config.small_function_lines = 1
        source = """
            def add(a: int, b: int) -> int:
                # adds

                return a + b
        """
        assert codes(tmp_path, source, config) == []


class TestPreambleOnly:
    def test_nothing_to_declare(self, tmp_path: Path) -> None:
        source = '''
            def reset() -> None:
                """resets the thing"""
        '''
        assert codes(tmp_path, source) == []

    def test_something_to_declare(self, tmp_path: Path) -> None:
        source = '''
            def add(a: int) -> int:
                """adds"""
                return a
        '''
        assert codes(tmp_path, source) == ["MDW323", "MDW325"]

    def test_class_without_attributes(self, tmp_path: Path) -> None:
        source = '''
            class Oops(Exception):
                """raised when things go wrong"""
        '''
        assert codes(tmp_path, source) == []


class TestReturns:
    def test_none_needs_no_returns(self, tmp_path: Path) -> None:
        source = '''
            def show(a: int) -> None:
                """
                shows a

                arguments:
                    `a: int`
                        thing to show
                """
        '''
        assert codes(tmp_path, source) == []

    def test_documented_none_is_fine(self, tmp_path: Path) -> None:
        source = '''
            def show(a: int) -> None:
                """
                shows a

                arguments:
                    `a: int`
                        thing to show

                returns: `None`
                """
        '''
        assert codes(tmp_path, source) == []

    def test_outdated_return_type(self, tmp_path: Path) -> None:
        source = '''
            def make() -> int:
                """
                makes a number

                returns: `str`
                    the number
                """
                return 1
        '''
        assert check(tmp_path, source) == [("MDW305", 5)]

    def test_equivalent_spellings_match(self, tmp_path: Path) -> None:
        source = '''
            from typing import Optional
            import pathlib

            def find() -> Optional[pathlib.Path]:
                """
                finds a path

                returns: `Path | None`
                    the path, if found
                """
                return None
        '''
        assert codes(tmp_path, source) == []

    def test_nested_forward_reference(self, tmp_path: Path) -> None:
        source = '''
            from collections.abc import Callable

            def bind(func: Callable[[int], "Result[int]"]) -> None:
                """
                binds

                arguments:
                    `func: Callable[[int], Result[int]]`
                        the function
                """
        '''
        assert codes(tmp_path, source) == []

    def test_multiple_return_types(self, tmp_path: Path) -> None:
        source = '''
            def parse() -> int | str:
                """
                parses

                returns:
                    `int`
                        a number
                    `str`
                        or text
                """
                return 1
        '''
        assert codes(tmp_path, source) == []


class TestGenerators:
    def test_yields_section(self, tmp_path: Path) -> None:
        source = '''
            from collections.abc import Iterator

            def count(n: int) -> Iterator[int]:
                """
                counts up

                arguments:
                    `n: int`
                        limit

                yields: `int`
                    each number
                """
                yield from range(n)
        '''
        assert codes(tmp_path, source) == []

    def test_outdated_yield_type(self, tmp_path: Path) -> None:
        source = '''
            from collections.abc import Iterator

            def count() -> Iterator[int]:
                """
                counts up

                yields: `str`
                    each number
                """
                yield 1
        '''
        assert codes(tmp_path, source) == ["MDW305"]

    def test_generator_needs_yields(self, tmp_path: Path) -> None:
        source = '''
            def count(n: int):
                """
                counts up

                arguments:
                    `n: int`
                        limit
                """
                yield n
        '''
        assert codes(tmp_path, source) == ["MDW325"]

    def test_returns_still_accepted(self, tmp_path: Path) -> None:
        source = '''
            from collections.abc import Iterator

            def count() -> Iterator[int]:
                """
                counts up

                returns: `Iterator[int]`
                    the numbers
                """
                yield 1
        '''
        assert codes(tmp_path, source) == []

    def test_yields_without_yield(self, tmp_path: Path) -> None:
        source = '''
            def count() -> list[int]:
                """
                counts up

                yields: `int`
                    each number

                returns: `list[int]`
                    the numbers
                """
                return [1]
        '''
        assert codes(tmp_path, source) == ["MDW313"]


class TestIgnoreComments:
    source = '''
        def add(a: int) -> int:
            """
            adds

            arguments:
                `b: int`
                    wrong name
            """  # meadow: ignore[{codes}]
            return a
    '''

    def test_precise_ignore_only_silences_named_codes(self, tmp_path: Path) -> None:
        result = codes(tmp_path, self.source.format(codes="MDW311"))
        assert result == ["MDW318", "MDW325"]

    def test_names_and_codes_mix(self, tmp_path: Path) -> None:
        result = codes(tmp_path, self.source.format(codes="MDW311, missingReturnsSection"))
        assert result == ["MDW318"]

    def test_category_code_covers_category(self, tmp_path: Path) -> None:
        assert codes(tmp_path, self.source.format(codes="MDW300")) == []

    def test_ignore_on_def_line_for_bare_function(self, tmp_path: Path) -> None:
        source = """
            def add(a: int) -> int:  # meadow: ignore[MDW100]
                return a
        """
        assert codes(tmp_path, source) == []

    def test_config_ignore(self, tmp_path: Path) -> None:
        config = Config.default()
        config.ignore = ["MDW311", "missingReturnsSection"]
        assert codes(tmp_path, self.source.format(codes=""), config) == ["MDW318"]


class TestPrivateAndSpecial:
    def test_private_method_skipped(self, tmp_path: Path) -> None:
        source = '''
            class Thing:
                """a thing"""

                def _helper(self, a: int) -> int:
                    return a
        '''
        assert codes(tmp_path, source) == []

    def test_methods_of_private_class_skipped(self, tmp_path: Path) -> None:
        source = """
            class _Thing:
                def helper(self, a: int) -> int:
                    return a
        """
        assert codes(tmp_path, source) == []

    def test_overloads_and_setters_skipped(self, tmp_path: Path) -> None:
        source = '''
            from typing import overload

            class Thing:
                """a thing"""

                @property
                def size(self) -> int:
                    """how big it is"""
                    return 1

                @size.setter
                def size(self, value: int) -> None:
                    pass

            @overload
            def get(a: int) -> int: ...
            @overload
            def get(a: str) -> str: ...
        '''
        assert codes(tmp_path, source) == []


class TestArguments:
    def test_starred_arguments(self, tmp_path: Path) -> None:
        source = '''
            def call(a: int, *args: int, **kwargs: str) -> None:
                """
                calls

                arguments:
                    `a: int`
                        a
                    `*args: int`
                        extra positionals
                    `**kwargs: str`
                        extra keywords
                """
        '''
        assert codes(tmp_path, source) == []

    def test_undocumented_starred_argument(self, tmp_path: Path) -> None:
        source = '''
            def call(a: int, *args: int) -> None:
                """
                calls

                arguments:
                    `a: int`
                        a
                """
        '''
        assert codes(tmp_path, source) == ["MDW318"]

    def test_backtick_in_wrapped_description(self, tmp_path: Path) -> None:
        source = '''
            def compare(a: int, b: int) -> None:
                """
                compares

                arguments:
                    `a: int`
                        the value, which is compared against
                        `c` in the usual way
                    `b: int`
                        the other
                """
        '''
        assert codes(tmp_path, source) == []

    def test_outdated_argument_type_and_default(self, tmp_path: Path) -> None:
        source = '''
            def scale(a: float, factor: int = 2) -> None:
                """
                scales

                arguments:
                    `a: int`
                        value
                    `factor: int = 3`
                        how much
                """
        '''
        assert check(tmp_path, source) == [("MDW304", 6), ("MDW304", 8)]

    def test_positional_only_and_keyword_only(self, tmp_path: Path) -> None:
        source = '''
            def call(a: int, /, b: int = 1, *, c: str = "x") -> None:
                """
                calls

                arguments:
                    `a: int`
                        a
                    `b: int = 1`
                        b
                    `c: str = "x"`
                        c
                """
        '''
        assert codes(tmp_path, source) == []

    def test_line_numbers_point_at_the_declaration(self, tmp_path: Path) -> None:
        source = '''
            def call(a: int) -> None:
                """
                calls

                arguments:
                    `a: int`
                        a
                    `zzz: int`
                        not an argument
                """
        '''
        assert check(tmp_path, source) == [("MDW311", 8)]


class TestClasses:
    def test_attributes(self, tmp_path: Path) -> None:
        source = '''
            class Cake:
                """
                a cake

                attributes:
                    `name: str`
                        name of the cake
                    `layers: int = 2`
                        how many layers
                    `_documented_secret: int = 0`
                        private, but documented anyway
                """

                name: str
                layers: int = 2
                _secret: str = ""
                _documented_secret: int = 0
        '''
        assert codes(tmp_path, source) == []

    def test_enum_members_are_optional(self, tmp_path: Path) -> None:
        source = '''
            from enum import Enum

            class Colour(Enum):
                """
                a colour

                attributes:
                    `RED: Colour`
                        red
                """

                RED = 1
                BLUE = 2
        '''
        assert codes(tmp_path, source) == []

    def test_methods_section_is_optional_but_checked(self, tmp_path: Path) -> None:
        source = '''
            class Thing:
                """
                a thing

                methods:
                    `def real()`
                        exists
                    `def imaginary()`
                        does not
                """

                def real(self) -> None:
                    """exists"""
        '''
        assert codes(tmp_path, source) == ["MDW310"]


class TestStructure:
    def test_section_order(self, tmp_path: Path) -> None:
        source = '''
            def risky(a: int) -> int:
                """
                does risky things

                arguments:
                    `a: int`
                        a

                returns: `int`
                    a result

                raises: `ValueError`
                    sometimes
                """
                return a
        '''
        assert codes(tmp_path, source) == ["MDW213"]

    def test_prose_mentioning_returns_is_not_a_section(self, tmp_path: Path) -> None:
        source = '''
            def reset() -> None:
                """
                resets the thing

                returns: early if already reset
                """
        '''
        assert codes(tmp_path, source) == ["MDW209"]

    def test_form_feed_cut(self, tmp_path: Path) -> None:
        source = '''
            def route(a: int) -> int:
                """
                a fastapi route
                \\f
                arguments:
                    `a: int`
                        a

                returns: `int`
                    a
                """
                return a
        '''
        assert codes(tmp_path, source) == []

    def test_misspelled_section(self, tmp_path: Path) -> None:
        source = '''
            def add(a: int) -> None:
                """
                adds

                argument:
                    `a: int`
                        a
                """
        '''
        assert "MDW210" in codes(tmp_path, source)


class TestSummaryLine:
    SECOND = '''
        def reset() -> None:
            """
            forgets everything

            and then some
            """
    '''
    FIRST = '''
        def reset() -> None:
            """forgets everything

            and then some
            """
    '''

    def test_second_line_by_default(self, tmp_path: Path) -> None:
        assert codes(tmp_path, self.SECOND) == []
        assert check(tmp_path, self.FIRST) == [("MDW215", 2)]

    def test_first_line_when_configured(self, tmp_path: Path) -> None:
        config = Config.default()
        config.multi_line_summary_on_line = 1
        assert codes(tmp_path, self.FIRST, config) == []
        assert codes(tmp_path, self.SECOND, config) == ["MDW214"]

    def test_single_line_docstrings_are_fine_either_way(self, tmp_path: Path) -> None:
        source = '''
            def reset() -> None:
                """forgets everything"""
        '''
        config = Config.default()
        assert codes(tmp_path, source, config) == []
        config.multi_line_summary_on_line = 1
        assert codes(tmp_path, source, config) == []


class TestOutgoing:
    def test_listed_method_has_to_exist(self, tmp_path: Path) -> None:
        source = '''
            class Cake:
                """
                a cake

                methods:
                    `def bake()`
                        bakes it
                    `def eat()`
                        eats it
                """

                def bake(self) -> None:
                    """bakes it"""
        '''
        assert codes(tmp_path, source) == ["MDW310"]

    def test_every_public_method_has_to_be_listed(self, tmp_path: Path) -> None:
        source = '''
            class Cake:
                """
                a cake

                methods:
                    `def bake()`
                        bakes it
                """

                def bake(self) -> None:
                    """bakes it"""

                def slice(self) -> None:
                    """slices it"""

                def _crumb(self) -> None:
                    pass

                def __len__(self) -> int:
                    return 1

                @property
                def size(self) -> int:
                    """how big it is"""
                    return 1
        '''
        assert check(tmp_path, source) == [("MDW317", 5)]

    def test_no_section_means_no_list_to_complete(self, tmp_path: Path) -> None:
        source = '''
            class Cake:
                """a cake"""

                def bake(self) -> None:
                    """bakes it"""
        '''
        assert codes(tmp_path, source) == []

    def test_module_functions(self, tmp_path: Path) -> None:
        source = '''
            """
            cakes

            functions:
                `def bake()`
                    bakes a cake
            """


            def bake() -> None:
                """bakes a cake"""


            def eat() -> None:
                """eats a cake"""


            class Cake:
                """a cake"""
        '''
        config = Config.default()
        config.module_docstrings = True
        assert codes(tmp_path, source, config) == ["MDW317"]


class TestDeclarationTypes:
    def test_type_needed_where_the_code_has_one(self, tmp_path: Path) -> None:
        source = '''
            def greet(name: str, times=1) -> None:
                """
                greets someone

                arguments:
                    `name`
                        who to greet
                    `times`
                        how many times
                """
        '''
        assert check(tmp_path, source) == [("MDW304", 6)]

    def test_default_may_be_left_out(self, tmp_path: Path) -> None:
        source = '''
            def greet(name: str = "you") -> None:
                """
                greets someone

                arguments:
                    `name: str`
                        who to greet
                """
        '''
        assert codes(tmp_path, source) == []

    def test_attribute_type_needed(self, tmp_path: Path) -> None:
        source = '''
            class Cake:
                """
                a cake

                attributes:
                    `name`
                        its name
                """

                name: str
        '''
        assert codes(tmp_path, source) == ["MDW302"]


class TestUsage:
    def test_example_and_examples_both_work(self, tmp_path: Path) -> None:
        for header in ("usage", "example", "examples"):
            source = f'''
                def reset() -> None:
                    """
                    forgets everything

                    {header}:
                        ```python
                        reset()
                        ```
                    """
            '''
            assert codes(tmp_path, source) == [], header
