"""a module whose body can fail, wherever it ends up running"""

from pathlib import Path

TEXT = Path("settings.txt").read_text()
