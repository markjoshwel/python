"""at demonic, the obvious check for each thing rules it out"""


def returned_early(done: int, total: int) -> float:
    if total == 0:
        return 0.0
    return done / total


def truthy(done: int, total: int) -> float:
    return done / total if total else 0.0


def positive(done: int, total: int) -> float:
    if total > 0:
        return done / total
    return 0.0


def at_least_one(done: int, total: int) -> float:
    return done / max(total, 1)


def mean(values: list[int]) -> float:
    if values:
        return sum(values) / len(values)
    return 0.0


def first(xs: list[str]) -> str:
    return xs[0] if xs else ""


def last(xs: list[str]) -> str:
    if not xs:
        return ""
    return xs[-1]


def second(xs: list[str]) -> str:
    if len(xs) >= 2:
        return xs[1]
    return ""


def pair(xs: list[str]) -> str:
    if len(xs) == 2:
        left, right = xs
        return left + right
    return ""


def at(xs: list[str], index: int) -> str:
    if 0 <= index < len(xs):
        return xs[index]
    return ""


def stripped(xs: list[str]) -> None:
    for index in range(len(xs)):
        xs[index] = xs[index].strip()
    for index, x in enumerate(xs):
        print(xs[index], x)


def keyed(table: dict[str, int], key: str) -> int:
    if key in table:
        return table[key]
    return 0


def keys(table: dict[str, int]) -> None:
    for key in table:
        print(table[key])
    for key in table.keys():
        print(table[key] + 1)


def popped(queue: list[str]) -> str:
    while queue:
        item = queue.pop()
        print(item.upper())
    if queue:
        return queue.pop()
    return ""


def removed(xs: list[str], x: str) -> None:
    if x in xs:
        xs.remove(x)


def parsed(text: str) -> int:
    if text.isdecimal() and len(text) <= 18:
        return int(text)
    try:
        return int(text, 16)
    except ValueError:
        return 0


# and these are still told


def undone(queue: list[str]) -> str:
    if queue:
        queue.pop()
        return queue.pop()
    return ""


def digits(text: str) -> int:
    # "²" is a digit, and int() can't read it
    if text.isdigit():
        return int(text)
    return 0


def below(xs: list[str], index: int) -> str:
    # -10 is below len(xs) too
    if index < len(xs):
        return xs[index]
    return ""


def rebound(total: int) -> float:
    if total:
        total = total - 1
        return 1 / total
    return 0.0


def grown(xs: list[str]) -> str:
    if len(xs) == 2:
        xs.append("")
        left, right = xs
        return left + right
    return ""


def another(xs: list[str], ys: list[str]) -> str:
    if xs:
        return ys[0]
    return ""
