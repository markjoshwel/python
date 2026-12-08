"""what the world can do to a program"""

import json
import os
import subprocess
import sys
import tomllib
from json import loads as json_loads
from pathlib import Path


def settings(path: Path) -> dict:
    return tomllib.loads(path.read_text())


def answer() -> int:
    return int(input("a number: "))


def main() -> None:
    home = os.environ["HOME"]
    fallback = os.environ.get("ELSEWHERE", home)

    with open(Path(home).joinpath("notes.json")) as file:
        notes = json.load(file)
    print(json_loads(sys.stdin.read()), notes, fallback)

    subprocess.run(["true"])
    subprocess.run(["false"], check=True)
    subprocess.run(["sleep", "9"], timeout=1)

    print(settings(Path("settings.toml")), answer())


if __name__ == "__main__":
    main()
