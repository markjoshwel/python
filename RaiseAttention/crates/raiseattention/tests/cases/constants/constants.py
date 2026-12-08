"""a ValueError from a function given only constants is the constants being wrong"""

import datetime
import ipaddress

LOCALHOST = "127.0.0.1"


def fixed() -> None:
    print(ipaddress.ip_address(LOCALHOST))
    print(datetime.date(2026, 12, 8))


def given(text: str, year: int) -> None:
    print(ipaddress.ip_address(text))
    print(datetime.date(year, 12, 8))
