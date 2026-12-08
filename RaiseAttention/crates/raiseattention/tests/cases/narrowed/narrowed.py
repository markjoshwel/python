"""a handler that re-raises only what passes an isinstance check"""


class LoadError(Exception):
    pass


class Missing(LoadError):
    pass


class Broken(LoadError):
    pass


def load(name: str) -> str:
    if not name:
        raise Missing(name)
    if name.startswith("!"):
        raise Broken(name)
    return name


def only_missing(names: list[str]) -> list[str]:
    loaded = []
    for name in names:
        try:
            loaded.append(load(name))
        except LoadError as error:
            if isinstance(error, Missing):
                raise error
            continue
    return loaded


def all_but_missing(name: str) -> str:
    try:
        return load(name)
    except LoadError as error:
        if not isinstance(error, (Broken,)):
            return ""
        raise error


def caught_wide(name: str) -> str:
    try:
        return load(name)
    except Exception as error:
        if isinstance(error, Missing):
            raise error
        return ""


def rebound(name: str) -> str:
    try:
        return load(name)
    except LoadError as error:
        if isinstance(error, Missing):
            error = LoadError(name)
            raise error
        return ""
