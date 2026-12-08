"""what the world can do to a program"""

import json
import os
import subprocess
import sys
import tomllib
from json import loads as json_loads
from pathlib import Path
from zipfile import ZipFile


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


def member(archive: ZipFile, name: str) -> bytes:
    # a corrupt or unsupported member, where a closed archive is a bug
    return archive.read(name)


def opened(archive: ZipFile, name: str) -> bytes:
    with archive.open(name) as file:
        return file.read()


def unpacked(archive: ZipFile, folder: Path) -> None:
    # and a member whose name is nothing once it's made safe
    archive.extract("notes.txt", folder)
    archive.extractall(folder)


if __name__ == "__main__":
    main()
