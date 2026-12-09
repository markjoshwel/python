"""making a uuid can't fail, unless it's handed something out of range"""

from uuid import NAMESPACE_DNS, uuid1, uuid3, uuid4, uuid5, uuid6, uuid7, uuid8


def made(name: str, number: int) -> list[str]:
    return [
        str(uuid1()),
        str(uuid3(NAMESPACE_DNS, name)),
        str(uuid4()),
        str(uuid5(NAMESPACE_DNS, name)),
        str(uuid6(number, number)),
        str(uuid7()),
        str(uuid8(number, number, number)),
    ]


# and these are still told: a node past 48 bits is a ValueError


def by_node(node: int) -> str:
    return str(uuid1(node))


def by_keyword(node: int) -> str:
    return str(uuid1(node=node, clock_seq=1))
