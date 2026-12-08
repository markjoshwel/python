"""what the mined file says was raised only before some version, from a note of what
changed, and is still raised on the newest python"""

import ctypes
import zipfile
from multiprocessing.connection import Connection
from pathlib import PosixPath, PurePath


def renamed(name: str) -> PurePath:
    # a suffix that doesn't start with a dot
    return PurePath(name).with_suffix("txt")


def checked(archive: zipfile.ZipFile) -> str | None:
    # an encrypted member with no password
    return archive.testzip()


def member(archive: zipfile.ZipFile, name: str) -> bytes:
    return archive.read(name)


def posix(name: str) -> PosixPath:
    # on windows
    return PosixPath(name)


def loaded(name: str) -> ctypes.OleDLL:
    return ctypes.OleDLL(name)


def received(connection: Connection) -> bytes:
    # a message longer than maxlength
    return connection.recv_bytes(16)
