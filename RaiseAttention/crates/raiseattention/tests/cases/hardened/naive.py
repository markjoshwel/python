"""settings from text, written as they first come to mind"""

from dataclasses import dataclass


@dataclass(frozen=True)
class Setting:
    key: str
    value: int


def parse(line: str) -> Setting:
    key, value = line.split("=")
    return Setting(key.strip(), int(value))


def parse_all(text: str) -> list[Setting]:
    return [parse(line) for line in text.splitlines() if line.strip()]


def ratio(done: int, total: int) -> float:
    return done / total


def average(values: list[int]) -> float:
    return sum(values) / len(values)


def pick(options: list[str], choice: int) -> str:
    return options[choice]


def first(options: list[str]) -> str:
    return options[0]


def lookup(settings: dict[str, int], key: str) -> int:
    return settings[key]


def take(queue: list[str]) -> str:
    return queue.pop()


def worst(settings: list[Setting]) -> int:
    return max(setting.value for setting in settings)


def report(text: str, choice: str) -> str:
    settings = parse_all(text)
    named = {setting.key: setting.value for setting in settings}
    level = lookup(named, "level")
    keys = [setting.key for setting in settings]
    picked = pick(keys, int(choice))
    share = ratio(level, worst(settings))
    mean = average([setting.value for setting in settings])
    return f"{picked}: {share:.0%} of the worst, {mean:.1f} on average, {first(keys)} {take(keys)}"
