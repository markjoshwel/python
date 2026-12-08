"""psycopg as the knowledge has it, reached through a type alias and a subscript of the
class, the way a store that keeps one connection would"""

# ra: strict

from collections.abc import Callable

from psycopg import Connection, OperationalError
from psycopg.errors import UniqueViolation

type Row = dict[str, object]
type Pooled = Connection[Row]


def connect_to(address: str) -> Pooled:
    return Connection[Row].connect(address, autocommit=True)


class Store:
    connection: Pooled | None

    def __init__(self, connect: Callable[[], Pooled]) -> None:
        self.connection = None

    def run(self, statement: str) -> list[Row]:
        try:
            if self.connection is None:
                self.connection = connect_to("postgresql://")
            with self.connection.cursor() as cursor:
                cursor.execute(statement)
                return cursor.fetchall()
        except OperationalError:
            return []

    def insert(self, statement: str) -> bool:
        try:
            self.run(statement)
        except UniqueViolation:
            return False
        return True
