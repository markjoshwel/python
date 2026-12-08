"""and everything pedantic tells, at demonic"""
# ra: demonic

import json
from pathlib import Path


def kinds(path: Path, text: str) -> None:
    print(path.read_text(), int(text), json.dumps(path), path.relative_to("/"))
    raise NotImplementedError
