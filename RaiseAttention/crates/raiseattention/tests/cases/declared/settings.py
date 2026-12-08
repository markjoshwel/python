"""
settings read as the program starts, and a module's body may say what it lets out too

raises:
    `OSError`
        if there's no settings file
    `KeyError`
        never, as nothing here looks anything up
"""

from pathlib import Path

TEXT = Path("settings.toml").read_text()
