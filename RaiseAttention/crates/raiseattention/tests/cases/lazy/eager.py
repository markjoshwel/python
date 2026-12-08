"""an eager import raises nothing where it's written: what the module's body raises is
told at the module, which anything may import"""

import settings


def show() -> None:
    print(settings.TEXT)
