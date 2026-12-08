"""a function handed to a call runs there, or is kept for later"""

from pathlib import Path
from threading import Thread

HANDLERS = {}


def size(path: Path) -> int:
    return path.stat().st_size


def clean(path: Path) -> None:
    path.unlink()


def later(path: Path) -> None:
    path.touch()


def twice(function, path: Path) -> None:
    function(path)
    function(path)


def register(name: str, function) -> None:
    HANDLERS[name] = function


def main() -> None:
    paths = [Path("a"), Path("b")]

    try:
        print(sorted(paths, key=size), list(map(size, paths)))
        twice(clean, paths[0])

        # these keep the function, so this handler isn't around it when it runs
        register("later", later)
        Thread(target=later, args=(paths[1],)).start()
    except OSError:
        pass
