"""a dict that a function read at another level gives still has a dict's methods here"""
# ra: demonic

from loops import listing


def first() -> None:
    found = listing()
    path = found.get("a")
    if path is not None:
        print(path.name)
