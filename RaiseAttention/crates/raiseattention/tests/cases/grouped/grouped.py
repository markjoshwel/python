"""findings grouped by the root they get out of, for check --by-root. what gets out of
show() from settings() is less than gets out of serve()"""

import json
from pathlib import Path


def settings() -> dict:
    return json.loads(Path("settings.json").read_text())


def notes() -> str:
    return Path("notes.txt").read_text()


def serve() -> None:
    settings()
    notes()


def show() -> None:
    try:
        settings()
    except ValueError:
        pass
    notes()


def ping() -> None:
    notes()


Path("started").write_text("")
