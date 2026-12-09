from typing import Annotated


class Visitor:
    def may_edit(self) -> bool:
        raise PermissionError("no")


def depends(x: object) -> object:
    return x


SignedIn = Annotated[Visitor, depends(1)]
Plain = Visitor
