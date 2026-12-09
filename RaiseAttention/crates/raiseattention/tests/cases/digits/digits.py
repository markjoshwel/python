"""text checked to be a number before it's read as one

isdecimal() is the check that rules a ValueError out: isdigit() is true of "²" and
isnumeric() of "½", which neither int() nor float() reads. int() refusing more digits
than python's limit is left out, as running out of memory is
"""

import os


def seconds(text: str) -> float:
    if (not text.isdecimal()) or (float(text) < 0.2):
        raise ValueError("a number of seconds, please")
    return float(text)


def hours(text: str) -> int:
    if (not text.isdecimal()) or (int(text) < 1):
        raise ValueError("a whole number of hours, please")
    print("hours", text)
    return int(text) * 3600


def too_large(declared: str, limit: int) -> bool:
    return declared.isdecimal() and (int(declared) > limit)


def ratio(text: str) -> float | None:
    return float(text) if text.isdecimal() else None


def counts(texts: list[str]) -> list[int]:
    found = []
    for text in texts:
        if not text.isdecimal():
            continue
        found.append(int(text))
    return found


def first(text: str) -> int:
    if text.isdecimal():
        return int(text)
    return 0


# and these are still told


def superscript(text: str) -> int:
    if (not text.isdigit()) or (int(text) < 1):
        raise ValueError("a whole number, please")
    return int(text)


def half(text: str) -> float:
    return float(text) if text.isnumeric() else 0.0


def digit(text: str) -> float:
    return float(text) if text.isdigit() else 0.0


def another(text: str, other: str) -> float:
    if not text.isdecimal():
        return 0.0
    return float(other)


def bound_again(text: str) -> float:
    if not text.isdecimal():
        return 0.0
    text = text + "."
    return float(text)


def changed_inside(text: str) -> float:
    if text.isdecimal():
        text = os.environ.get("NUMBER", "")
        return float(text)
    return 0.0
