"""finding the function behind a call"""

from pathlib import Path
from typing import Protocol


class StoreError(Exception):
    pass


class Store(Protocol):
    def get(self, key: str) -> bytes: ...
    def put(self, key: str, value: bytes) -> None: ...


class FolderStore:
    def __init__(self, root: Path) -> None:
        self.root = root

    def get(self, key: str) -> bytes:
        return self.root.joinpath(key).read_bytes()

    def put(self, key: str, value: bytes) -> None:
        self.root.joinpath(key).write_bytes(value)

    @property
    def size(self) -> int:
        return self.root.stat().st_size


class MemoryStore:
    def __init__(self) -> None:
        self.kept: dict[str, bytes] = {}

    def get(self, key: str) -> bytes:
        if key not in self.kept:
            raise StoreError(key)
        return self.kept[key]

    def put(self, key: str, value: bytes) -> None:
        self.kept[key] = value


class Base:
    def run(self) -> None:
        self.step()

    def step(self) -> None:
        raise NotImplementedError


class Loud(Base):
    def step(self) -> None:
        raise StoreError("loud")


class Report:
    def __enter__(self) -> "Report":
        Path("report.txt").touch()
        return self

    def __exit__(self, *details: object) -> None:
        pass


def through_a_protocol(store: Store) -> bytes:
    return store.get("key")


def through_an_attribute() -> int:
    store = FolderStore(Path("."))
    return store.size


def through_a_base(task: Base) -> None:
    task.run()


def through_a_with() -> None:
    with Report():
        pass


def by_name_alone(somewhere) -> str:
    return somewhere.read_text()
