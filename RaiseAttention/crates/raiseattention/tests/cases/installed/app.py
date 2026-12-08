"""what an installed package's docstring says it raises, under the name its package exports"""

from keys import Bulk, Client, KeysError


def caught() -> None:
    try:
        Client().fetch()
    except KeysError:
        pass


def uncaught() -> None:
    Client().fetch()


def said_and_raised() -> None:
    # its source raises it too, which alone would be a maybe: the docstring makes it a condition
    Bulk().fetch_all()
