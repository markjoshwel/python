"""the same at demonic, where a name that won't encode is told too"""
# ra: demonic

import uuid


def made() -> str:
    return uuid.uuid4().hex + uuid.uuid7().hex + uuid.uuid1().hex


def named(name: str) -> str:
    return uuid.uuid5(uuid.NAMESPACE_URL, name).hex


def noded(node: int) -> str:
    return uuid.uuid1(node).hex
