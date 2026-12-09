"""what a protocol says of whatever fits it, and what it leaves unsaid"""

from typing import Protocol


class Job(Protocol):
    def __call__(self) -> int:
        """
        run the job

        raises:
            `ValueError`
                when the job is bad
        """
        ...


class Safe(Protocol):
    def __call__(self) -> int:
        """
        run what can't fail

        raises: nothing
        """
        ...


class Quiet(Protocol):
    def __call__(self) -> int: ...


class Store(Protocol):
    def get(self, key: str) -> str: ...

    def put(self, key: str) -> None:
        """
        keep it

        raises:
            `OSError`
                when the disk is full
        """
        ...


class Spare(Protocol):
    """nothing is typed as this one, and its declaration is no dead one"""

    def spare(self) -> None:
        """
        raises:
            `LookupError`
                when there's none to spare
        """
        ...


class Disk:
    def get(self, key: str) -> str:
        raise KeyError(key)

    def put(self, key: str) -> None:
        raise OSError("full")


def bad() -> int:
    raise KeyError("k")


def declared(job: Job) -> int:
    # told: what Job says it raises, and what the function handed in as one does
    return job()


def minded(job: Job) -> int:
    try:
        return job()
    except ValueError:
        return 0


def safe(job: Safe) -> int:
    return job()


def quiet(job: Quiet) -> int:
    # told: Quiet doesn't say, and code outside the project may fit it too
    return job()


def stored(store: Store) -> str:
    # told: OSError from the protocol and from Disk, and get() for saying nothing
    store.put("a")
    return store.get("a")


def main() -> None:
    declared(bad)
    stored(Disk())
