"""things that can raise on paper and never do in a program that works"""

import re
import sys
from dataclasses import dataclass, field

PATTERN = re.compile(r"\d+")
WORDS = r"\w+"


@dataclass
class Thing:
    names: list[str] = field(default_factory=list)


def main() -> None:
    thing = Thing()
    print(str(thing), repr(thing), len(thing.names))
    print(int("3"), float("1.5"), int(3.7), int(len(thing.names)))

    numbers = iter([1, 2])
    print(next(numbers, None))

    print(re.compile(WORDS).match("word"), re.search("a+", "aaa"))
    print(sorted(thing.names), max(1, 2), {}.get("key"))
    sys.exit(0)


if __name__ == "__main__":
    main()
