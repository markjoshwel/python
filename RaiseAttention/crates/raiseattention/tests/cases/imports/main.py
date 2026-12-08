import app
from app import AppError, load
from app import store as kept


def handled() -> str:
    try:
        return load("a") + kept.load("b") + app.load("c")
    except AppError:
        return ""
    except (OSError, ValueError):
        return ""


def unhandled() -> str:
    try:
        return app.store.load("d")
    except app.errors.MissingError:
        return ""
