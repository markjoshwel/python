"""an exception class a module passes on from somewhere else keeps the name we know it by"""

from compression import zstd
from compression.zstd import ZstdError
import lzma
import zlib
from zipfile import BadZipFile, ZipFile


def imported(archive: ZipFile) -> bytes:
    try:
        return archive.read("a")
    except (OSError, ValueError, EOFError, NotImplementedError, lzma.LZMAError, zlib.error, BadZipFile, ZstdError):
        return b""


def dotted(archive: ZipFile) -> bytes:
    try:
        return archive.read("a")
    except (OSError, ValueError, EOFError, NotImplementedError, lzma.LZMAError, zlib.error, BadZipFile, zstd.ZstdError):
        return b""


def uncaught(archive: ZipFile) -> bytes:
    try:
        return archive.read("a")
    except (OSError, ValueError, EOFError, NotImplementedError, lzma.LZMAError, zlib.error, BadZipFile):
        return b""
