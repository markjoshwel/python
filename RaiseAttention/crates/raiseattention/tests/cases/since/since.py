"""a project that stops short of 3.14 can't meet what's only raised from 3.14 on"""

from zipfile import BadZipFile, ZipFile
from zlib import error as ZlibError
from lzma import LZMAError


def member(path: str) -> bytes:
    """zstd members are read from 3.14 on, so there's no ZstdError to catch here"""

    try:
        with ZipFile(path) as archive:
            return archive.read("member")

    except (OSError, ValueError, BadZipFile, EOFError, NotImplementedError, LZMAError, ZlibError, RuntimeError):
        return b""
