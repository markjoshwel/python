"""a buffer in memory can't fail the way a file can"""

import io
from io import BytesIO
from zipfile import ZipFile


def from_memory(data: bytes) -> None:
    with ZipFile(BytesIO(data)) as archive:
        print(archive.namelist())


def from_a_name(data: bytes) -> None:
    buffer = io.BytesIO(data)
    ZipFile(buffer)


def from_disk(name: str) -> None:
    ZipFile(name)
