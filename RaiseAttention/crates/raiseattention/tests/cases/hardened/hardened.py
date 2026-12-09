"""settings from text, written so nothing in it can fail"""

from dataclasses import dataclass


@dataclass(frozen=True)
class Setting:
    key: str
    value: int


def parse(line: str) -> Setting | None:
    key, sep, value = line.partition("=")
    if not sep:
        return None
    try:
        number = int(value)
    except ValueError:
        return None
    return Setting(key.strip(), number)


def parse_all(text: str) -> list[Setting]:
    parsed = [parse(line) for line in text.splitlines() if line.strip()]
    return [setting for setting in parsed if setting is not None]


def ratio(done: int, total: int) -> float:
    if total == 0:
        return 0.0
    return done / total


def average(values: list[int]) -> float:
    if not values:
        return 0.0
    return sum(values) / len(values)


def pick(options: list[str], choice: int) -> str | None:
    if 0 <= choice < len(options):
        return options[choice]
    return None


def first(options: list[str]) -> str:
    return options[0] if options else ""


def lookup(settings: dict[str, int], key: str) -> int:
    return settings.get(key, 0)


def take(queue: list[str]) -> str | None:
    if queue:
        return queue.pop()
    return None


def worst(settings: list[Setting]) -> int:
    return max((setting.value for setting in settings), default=0)


def report(text: str, choice: str) -> str:
    settings = parse_all(text)
    named = {setting.key: setting.value for setting in settings}
    level = lookup(named, "level")
    keys = [setting.key for setting in settings]
    picked = pick(keys, int(choice)) if choice.isdecimal() and len(choice) < 10 else None
    share = ratio(level, worst(settings))
    mean = average([setting.value for setting in settings])
    return f"{picked}: {share:.0%} of the worst, {mean:.1f} on average, {first(keys)} {take(keys)}"
