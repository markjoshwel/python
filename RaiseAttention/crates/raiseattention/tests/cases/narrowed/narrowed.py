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


class StoreError(OSError):
    pass


class Busy(StoreError):
    pass


class Denied(StoreError):
    pass


class Unavailable(Exception):
    pass


def fetch(key: str) -> bytes:
    if not key:
        raise TimeoutError(key)
    if key == "busy":
        raise Busy(key)
    if key == "denied":
        raise Denied(key)
    return key.encode()


def _is_outage(error: OSError) -> bool:
    """the network, or the store saying it's busy, and not the store saying no"""
    return (not isinstance(error, StoreError)) or isinstance(error, Busy)


def outage_raised(key: str) -> bytes:
    # an outage is raised as Unavailable, and the rest again: only Denied
    try:
        return fetch(key)
    except OSError as error:
        if _is_outage(error):
            raise Unavailable(key) from error
        raise


def _is_logged_outage(error: OSError) -> bool:
    print(error)
    return isinstance(error, Busy)


def logged_raised(key: str) -> bytes:
    # a check that does anything more isn't read, so all of it gets out again
    try:
        return fetch(key)
    except OSError as error:
        if _is_logged_outage(error):
            raise Unavailable(key) from error
        raise


def busy_kept(key: str) -> bytes:
    # a bare raise after the check lets out what didn't pass it
    try:
        return fetch(key)
    except OSError as error:
        if isinstance(error, Busy):
            return b""
        raise
