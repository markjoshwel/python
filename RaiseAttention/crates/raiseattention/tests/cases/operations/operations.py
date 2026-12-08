"""at demonic, what python raises without a call is told too"""

from pathlib import Path


def divided(a: int, b: int) -> None:
    print(a / b, a // b, a % b, divmod(a, b))


def written(a: int, base: Path, name: str) -> None:
    # by a number that isn't 0, a path joined, and text formatted
    print(a / 2, a % 10, a // -3, base / "name", "%s!" % name)


def indexed(xs: list[str], table: dict[str, int], pair: tuple[str, str], anything, key: str) -> None:
    print(xs[0], table[key], pair[1], anything[key])
    # a slice of a builtin is never out of range
    print(xs[1:], anything[:2])


def stored(xs: list[str], table: dict[str, int], key: str) -> None:
    xs[3] = key
    table[key] = 1
    table[key] += 1
    del table[key]


def unpacked(text: str, pair: tuple[str, str], items: list[str]) -> None:
    a, b = text.split()
    first, *rest = items
    # as long as the names, from how it's written or what it is
    c, d = pair
    e, f, g = text.partition(",")
    h, i = 1, 2
    for index, item in enumerate(items):
        print(a, b, c, d, e, f, g, h, i, first, rest, index, item)
    for left, right in zip(items, items):
        print(left.upper(), right.lower())


def methods(xs: list[str], table: dict[str, int], seen: set[str], word: str, data: bytes) -> None:
    xs.pop()
    xs.remove(word)
    seen.remove(word)
    print(xs.index(word), table.pop(word), next(iter(xs)), chr(len(xs)))
    print(word.encode(), data.decode())
    # these can't fail
    print(table.pop(word, 0), next(iter(xs), ""), word.encode(errors="replace"), table.get(word))
    print(" ".join(xs), word.strip().split(","), sorted(seen), xs.copy().count(word))


class Grid:
    def __init__(self, cells: dict[int, str]) -> None:
        self.cells = cells

    def __getitem__(self, index: int) -> str:
        if index not in self.cells:
            raise LookupError(index)
        return self.cells.get(index, "")

    def __str__(self) -> str:
        if not self.cells:
            raise RuntimeError("an empty grid")
        return "grid"

    def __len__(self) -> int:
        return len(self.cells)

    def __truediv__(self, parts: int) -> int:
        return len(self.cells) // max(parts, 1)


def dunders(grid: Grid) -> None:
    # what the project's own class does for each is followed into it
    print(grid[1], f"{grid}", str(grid), grid / 0, len(grid))
    print(repr(grid), f"{grid!r}")


def asserted(count: int) -> None:
    assert count > 0
