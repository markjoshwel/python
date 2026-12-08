"""a value followed a short way back to where it came from, inside one function"""

import os
import re
from pathlib import Path


def walked(root: Path) -> list[str]:
    found = []
    for current, directories, filenames in os.walk(root):
        here = Path(current)
        for name in filenames:
            path = here.joinpath(name)
            found.append(path.relative_to(root).as_posix())
    return found


def walked_by_path(root: Path) -> None:
    for directory, _, filenames in root.walk():
        for name in filenames:
            print((directory / name).relative_to(root))


def globbed(base: Path) -> None:
    paths: list[Path] = sorted(base.glob("*.txt"))
    kept = {path for path in base.rglob("*") if path.is_file()}
    both = list(path for pattern in ("a", "b") for path in base.glob(pattern))
    for path in paths:
        print(path.relative_to(base))
    print([path.relative_to(base) for path in sorted(set(paths) | kept)])
    for path in reversed(both):
        print(path.relative_to(base))


def smallest(first: int, rest: list[int]) -> int:
    candidates = [first, *rest]
    return min(candidates)


def zipped(left: list[int], right: list[int]) -> list[int]:
    return [max(pair) for pair in zip(left, right)]


def within(steps: list[int]) -> int:
    busy = [step for step in steps if step > 3]
    if busy:
        return max(steps)
    return 0


def after_a_check(urls: list[str]) -> int:
    if not urls:
        return 0
    return max(len(url) for url in urls)


def patterns(text: str) -> bool:
    written = [r"^a", r"^b"]
    return any(re.search(pattern, text) for pattern in (*written, r"^c"))


# and these are still told


def joined_on_anything(base: Path, name: str) -> Path:
    # name may be absolute, and joining it on leaves base behind
    path = base.joinpath(name)
    return path.relative_to(base)


def bound_again(base: Path, others: list[Path]) -> None:
    paths = sorted(base.glob("*"))
    paths = others
    for path in paths:
        print(path.relative_to(base))


def added_to(base: Path, other: Path) -> None:
    paths = sorted(base.glob("*"))
    paths.append(other)
    for path in paths:
        print(path.relative_to(base))


def handed_on(base: Path) -> None:
    paths = list(base.glob("*"))
    change(paths)
    for path in paths:
        print(path.relative_to(base))


def aliased(base: Path, other: Path) -> None:
    paths = list(base.glob("*"))
    more = paths
    more.append(other)
    for path in paths:
        print(path.relative_to(base))


def in_another_function(base: Path) -> None:
    paths = list(base.glob("*"))

    def inner() -> None:
        for path in paths:
            print(path.relative_to(base))

    inner()


def added_while_going(base: Path, other: Path) -> None:
    paths = list(base.glob("*"))
    for path in paths:
        print(path.relative_to(base))
        paths.append(other)


def built_by_appending(base: Path) -> None:
    found = []
    for path in base.glob("*"):
        found.append(path)
    for path in found:
        print(path.relative_to(base))


def filtered(numbers: list[int]) -> int:
    candidates = [number for number in numbers if number > 0]
    return min(candidates)


def a_branch(flag: bool) -> int:
    if flag:
        candidates = [1]
    else:
        candidates = []
    return min(candidates)


def change(paths: list[Path]) -> None:
    paths.clear()
