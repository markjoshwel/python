"""ways to say an exception is meant to get out"""

import json
from pathlib import Path


class ConfigError(Exception):
    pass


def load(path: Path) -> dict:
    """
    read a configuration file

    arguments:
        `path: Path`
            where it is

    raises:
        `OSError`
            if it can't be read
        `ConfigError`
            if it isn't a table

    returns: `dict`
        the configuration
    """

    loaded = json.loads(path.read_text())
    if not isinstance(loaded, dict):
        raise ConfigError(path)

    return loaded


def remove(path: Path) -> None:  # ra: ignore[OSError]
    path.unlink()


def write(path: Path, text: str) -> None:
    path.write_text(text)  # ra: ignore[OSError]


def spread(path: Path) -> None:
    path.joinpath("a").write_text(
        "over several lines",
    )  # raiseattention: ignore[OSError]


def unlisted(path: Path) -> None:
    path.write_text("")  # ra: ignore[ValueError]


def careless(path: Path) -> None:
    path.write_text("")  # ra: ignore
