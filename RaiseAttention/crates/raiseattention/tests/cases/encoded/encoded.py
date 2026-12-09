"""what an encoder whose output is all ASCII made decodes, as ASCII or anything like it"""

import base64
import binascii
from base64 import b85encode, urlsafe_b64encode
from hashlib import sha256
from pathlib import Path


def token(data: bytes) -> str:
    return urlsafe_b64encode(data).rstrip(b"=").decode("ascii")


def challenge(verifier: str) -> str:
    return urlsafe_b64encode(sha256(verifier.encode()).digest()).rstrip(b"=").decode()


def every(data: bytes, pad: bytes) -> list[str]:
    return [
        base64.b64encode(data).decode("utf-8"),
        base64.b64encode(data, wrapcol=76).strip().decode(encoding="UTF8"),
        base64.standard_b64encode(data).decode("latin-1"),
        base64.b32encode(data).lstrip(pad).decode("us-ascii"),
        base64.b32hexencode(data, padded=False).decode(),
        base64.b16encode(data)[:8].decode("ascii", "strict"),
        base64.a85encode(data, adobe=True).decode(errors="replace"),
        base64.z85encode(data).decode(),
        base64.encodebytes(data).replace(b"\n", b"").decode(),
        b85encode(data, True).decode("iso-8859-1"),
        binascii.hexlify(data).decode(),
        binascii.b2a_hex(data).decode("utf8"),
        binascii.b2a_base64(data, newline=False).decode(),
    ]


# and these are still told


def from_a_file(path: Path) -> str:
    return path.read_bytes().rstrip(b"=").decode("ascii")


def other_codec(data: bytes) -> str:
    return base64.b64encode(data).decode("utf-16")


def other_alphabet(data: bytes, altchars: bytes) -> list[str]:
    return [
        base64.b64encode(data, altchars).decode(),
        binascii.hexlify(data, "\xe9").decode(),
        binascii.b2a_base64(data, alphabet=altchars).decode(),
    ]


def replaced(data: bytes, other: bytes) -> list[str]:
    return [
        base64.b64encode(data).replace(b"+", other).decode(),
        base64.b64encode(data).replace(b"+", "é".encode()).decode(),
    ]


def kept(data: bytes) -> str:
    encoded = base64.b64encode(data)
    return encoded.decode()


def hashed(data: bytes) -> str:
    return sha256(data).digest().decode()


def b64encode(data: bytes) -> bytes:
    return data


def own(data: bytes) -> str:
    return b64encode(data).decode()
