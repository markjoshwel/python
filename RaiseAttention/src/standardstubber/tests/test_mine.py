"""
tests for standardstubber, on a few lines of made-up documentation
  with all my heart, 2026, mark joshwel <mark@joshwel.co>
  SPDX-License-Identifier: Unlicense OR 0BSD
"""

from pathlib import Path

from standardstubber import Classes, introspect, mine, render

PAGE = """\
:mod:`!json` --- JSON encoder and decoder
==========================================

.. module:: json

.. function:: loads(s, *, cls=None)
              load(fp, *, cls=None)

   Deserialize *s*. If the data is not a valid JSON document, a
   :exc:`JSONDecodeError` will be raised.

   .. versionchanged:: 3.6
      An :exc:`OSError` used to be raised.

.. function:: dumps(obj)

   Serialize *obj*. A :exc:`RecursionError` is no longer raised here.

.. class:: JSONDecoder(*, strict=True)

   Simple JSON decoder.

   .. method:: decode(s)

      Return the Python representation of *s*. Raises :exc:`~json.JSONDecodeError`
      if it isn't valid, and :exc:`.MadeUpError` if we don't know the class.

      .. versionchanged:: 3.12
         Previously, :exc:`~json.JSONDecodeError` was raised on empty input too.

   Constructing one with a bad argument raises :exc:`ValueError`.

.. currentmodule:: None

.. function:: open(file)

   Open *file*. If the file cannot be opened, an :exc:`OSError` is raised.
"""


def test_mine(tmp_path: Path) -> None:
    """
    what's said to be raised is found, and what's said not to be isn't. what a note
    says used to be raised is found with the version it stopped at, unless it still is

    arguments:
        `tmp_path: Path`
            where the made-up documentation goes
    """

    tmp_path.joinpath("library").mkdir()
    _ = tmp_path.joinpath("library/json.rst").write_text(PAGE, encoding="utf-8")

    classes = Classes(
        bases={
            "json.JSONDecodeError": ("ValueError",),
            "ValueError": ("Exception",),
            "OSError": ("Exception",),
        },
        aliases={},
    )

    assert mine(tmp_path, classes) == {
        "json.loads": {"json.JSONDecodeError", "OSError before 3.6"},
        "json.load": {"json.JSONDecodeError", "OSError before 3.6"},
        "json.JSONDecoder": {"ValueError"},
        "json.JSONDecoder.decode": {"json.JSONDecodeError"},
        "open": {"OSError"},
    }


def test_introspect() -> None:
    """the running python's classes get the names RaiseAttention uses"""

    classes = introspect()

    assert classes.bases["json.JSONDecodeError"] == ("ValueError",)
    assert classes.bases["FileNotFoundError"] == ("OSError",)
    assert classes.bases["queue.Empty"] == ("Exception",)
    assert classes.aliases["socket.timeout"] == "TimeoutError"
    assert classes.aliases["IOError"] == "OSError"


def test_render() -> None:
    """a .pyras file has classes, then aliases, then raises, each sorted"""

    classes = Classes(
        bases={"b.Error": ("OSError",), "a.Error": ("b.Error", "ValueError")},
        aliases={"c.error": "b.Error"},
    )
    text = render("3.15", classes, {"b.read": {"b.Error", "OSError"}, "a.read": {"a.Error"}})

    assert text.splitlines()[6:] == [
        "class a.Error(b.Error, ValueError)",
        "class b.Error(OSError)",
        "",
        "alias c.error b.Error",
        "",
        "a.read: a.Error",
        "b.read: OSError, b.Error",
    ]
