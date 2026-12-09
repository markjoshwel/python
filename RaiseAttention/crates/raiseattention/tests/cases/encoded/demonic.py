"""a slice, at demonic, where it's bytes still. nothing says what b16encode raises"""
# ra: demonic

from base64 import b16encode


def short(data: bytes) -> str:
    return b16encode(data)[:8].decode()


# and these are still told


def sliced(data: bytes) -> str:
    return data[:8].decode()


def other_codec(data: bytes) -> str:
    return b16encode(data)[:8].decode("cp037")
