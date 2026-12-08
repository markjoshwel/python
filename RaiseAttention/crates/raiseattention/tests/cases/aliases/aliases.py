"""a class reached through a type alias, or a subscript of it, is that class. the methods
have names too common to guess a class from, so nothing's found by name alone"""

from typing import TypeAlias


class Row:
    pass


class Connection[R]:
    @classmethod
    def open(cls, address: str) -> "Connection[R]":
        if not address:
            raise ConnectionError(address)
        return cls()

    def read(self) -> list[R]:
        raise TimeoutError("the server took too long")


type Pool = Connection[Row]
Older: TypeAlias = Connection[Row]
Plain = Connection[Row]


def opened(address: str) -> Connection[Row]:
    return Connection[Row].open(address)


def by_statement(connection: Pool) -> list[Row]:
    return connection.read()


def by_annotation(connection: Older) -> list[Row]:
    return connection.read()


def by_assignment(connection: Plain) -> list[Row]:
    return connection.read()


def held(connection: Connection[Row] | None) -> list[Row]:
    return connection.read() if connection is not None else []


def maybe(connection: Pool | None) -> list[Row]:
    return connection.read() if connection else []
