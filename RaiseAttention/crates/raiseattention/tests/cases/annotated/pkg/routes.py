from pkg.gate import Plain, SignedIn


def a(v: SignedIn) -> bool:
    return v.may_edit()


def b(v: Plain) -> bool:
    return v.may_edit()
