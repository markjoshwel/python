"""raising a value held by something we can't see into, which isn't a class by that name"""

import struct

import _native as core


class error(Exception):
    pass


def deferred() -> None:
    # whatever core.ex holds, as PIL raises its DeferredError's exception
    raise core.ex


def known_lowercase() -> None:
    raise struct.error("bad")


def own_lowercase() -> None:
    raise error("bad")
