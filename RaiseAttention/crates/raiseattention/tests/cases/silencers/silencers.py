"""silencers that stop nothing are told, so they don't pile up"""

from pathlib import Path


def caught(path: Path) -> str:
    try:
        return path.read_text()  # ra: ignore[OSError]
    except OSError:
        return ""


def nothing_here() -> int:
    return 1 + 1  # ra: ignore[ValueError]


def raises(path: Path) -> None:
    path.unlink()


def at_the_call(path: Path) -> None:
    raises(path)  # ra: ignore[OSError]


def maybe(text: str) -> int:
    return int(text)  # ra: ignore[ValueError]


def misspelt(path: Path) -> None:
    path.touch()  # ra: ignore[OSErorr]


def partly(path: Path) -> str:
    return path.read_text()  # ra: ignore[OSError, UnicodeDecodeError, KeyError]


def documented(path: Path) -> None:
    """
    remove a file

    raises:
        `OSError`
            if it can't be
        `ValueError`
            never, any more
    """

    path.unlink()


def narrower(path: Path) -> None:
    """
    remove a file

    raises:
        `FileNotFoundError`
            if it isn't there
    """

    path.unlink()  # ra: ignore[OSError]


def helper(path: Path) -> None:
    """
    a function something calls documents for its callers, and isn't a root

    raises:
        `KeyError`
            never
    """

    path.unlink()


def calls_helper(path: Path) -> None:  # ra: ignore[OSError]
    helper(path)


def quiet() -> None:  # ra: ignore[OSError]
    print("nothing")


def unseen(thing) -> None:
    """
    a call we can't place may raise anything, so what's said of it is taken on trust

    raises:
        `ConnectionError`
            if the thing isn't there
    """

    thing.fetch()  # ra: ignore[TimeoutError]


def chained(path: Path) -> str:
    # each call of a chain is told at its own name, and an ignore covers the lines from
    # there to the end of the statement
    return path.resolve(strict=True).read_text()


def chained_ignored(path: Path) -> str:
    return path.resolve(strict=True).read_text()  # ra: ignore[OSError, UnicodeDecodeError]


def chain_ignored_below(path: Path) -> str:
    return (
        path.resolve(strict=True)
        .read_text()  # ra: ignore[OSError, UnicodeDecodeError]
    )


def chain_ignored_above(path: Path) -> str:
    return (
        path.resolve(strict=True)  # ra: ignore[OSError, UnicodeDecodeError]
        .read_text()
    )
