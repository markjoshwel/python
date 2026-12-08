"""what an installed package's docstring says it raises, under the name its package exports"""

from keys import Client, KeysError


def caught() -> None:
    try:
        Client().fetch()
    except KeysError:
        pass


def uncaught() -> None:
    Client().fetch()
