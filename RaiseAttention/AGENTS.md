# working on RaiseAttention

read [docs/MODEL.md](docs/MODEL.md) first. every change is judged against it: does this
make what's told more worth reading, or less?

## where things are

```text
crates/raiseattention/src/
  extract.rs    one python file to a skeleton (ir.rs): functions, bindings, calls, raises, handlers
  docstring.rs  the raises a docstring declares
  know.rs       kinds, levels, and the .pyras knowledge
  world.rs      the project: configuration, which files, where installed packages are
  link.rs       what each call calls, and what that raises
  flow.rs       what gets out of each function, and so what's a finding
  report.rs     findings as text and json
  lsp.rs        findings for an editor, and quick fixes for them
  main.rs       the command
crates/raiseattention/knowledge/
  stdlib-3.15.pyras   mined by standardstubber, never edited by hand
  curated.pyras       the standard library by hand, read after it
  demonic.pyras       the builtin types by hand, read only at `demonic`
  packages/           other packages by hand, a file each, read with it
crates/raiseattention/tests/
  cases/        a small project per directory, with the expected.txt it should give
  cases.rs      runs them
  lsp.rs        a conversation with the language server
editors/zed/    the zed extension, its own cargo project (wasm32-wasip2)
src/standardstubber/    python: mines cpython's documentation into stdlib-3.15.pyras
```

a file goes extract → link → flow → report. extraction knows one file and nothing else,
so its result is cached by path and content. linking and flow are done over for the
whole project every time, and that's fast enough that there's no cache on disk

## checks

```text
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

and for the python, from this folder after `uv sync --group dev`:

```text
uv run ruff check src && uv run ruff format --check src
uv run basedpyright src/standardstubber
uv run mypy src/standardstubber
uv run meadoc check src/standardstubber
uv run pytest src/standardstubber
```

## changing what's told

- add a case to `tests/cases`, or a line to one that's there, before changing the code
- `RAISEATTENTION_BLESS=1 cargo test` rewrites every `expected.txt`. read the diff before
  believing it
- then run it on a real project or two with `--stats`, and read what's new. a change
  that adds ten findings to get one right isn't done
- a wrong or missing fact about a library goes in `curated.pyras`, or in
  `packages/<package>.pyras` if it isn't the standard library, not in the code.
  [docs/PYRAS.md](docs/PYRAS.md) is the format

regenerating the mined file needs the source of the same python that's running:

```text
cd src/standardstubber
python3.15 -m standardstubber /path/to/Python-3.15.x -o ../../crates/raiseattention/knowledge/stdlib-3.15.pyras
```

## things that will bite

- the ruff crates are pinned to one exact version, `=0.0.23`, because they make no
  stability promise. 0.0.23 needs rust 1.98 or newer. moving them can mean moving
  `rust-toolchain.toml` too, and `editors/zed/rust-toolchain.toml` keeps to the same rust
- output has to be the same on every run. keep to `BTreeMap` and sorted vectors anywhere
  order can reach the output
- the cases run with `external = false`, so nothing installed is read and they say the
  same on every machine. a case that sets `venv` brings its own installed packages,
  like `cases/installed`. `.gitignore` ignores `lib/`, so `git add -f` them
- paths in a report are written with `/` on every platform, and the cases are checked out
  with lf line endings. the `checker` job in CI runs on linux, windows and macos
- `clippy --fix` once turned a comparison in `tests/lsp.rs` into one that never matched.
  run the tests after it
- `demonic` mustn't move the other levels. extraction is cached and can't know the
  level, so it always makes what `demonic` needs: `Node::Op`, `Args.guarded`, fleeting
  facts, and the `Expr` variants that are Unknown elsewhere or carry what they were
  before (`Builtin`, `Demonic`, `Either`, `Mapping`). linking acts on them only where the
  module is at `demonic`. after a change, run main's build and yours at the other three
  levels on a real project or two and diff them, `--unplaced` and `--json` too
- a fact added where there wasn't one moves `strict`. one only `demonic` should go by goes
  in `fleeting`, which only `demonic`'s checks read

## the repository

this folder is one project in [markjoshwel/python](https://github.com/markjoshwel/python).
commands here run from `RaiseAttention/`, not the repository root

- commit messages start with `raiseattention: `, and tags with `raiseattention-`, like
  `raiseattention-2026.12.9-beta.1`
- after the prefix, commit messages are all lowercase and terse, subject and body, like
  the prose here. names keep their case: `AGENTS.md`, `ZeroDivisionError`, `PyPI`. the
  register, from the owner's own: `grassplain: working python emitter, stricter config,
  tests and ci`, `meta: relicence from unlicense to 0bsd`
- CI is `.github/workflows/raiseattention.yml` at the repository root, since github only
  reads workflows from there
- libsightseeing and libsoulsearching used to live in `src/`. libsightseeing is its own
  project in the repository now, and libsoulsearching was dropped

## releasing

built on a mac and uploaded by hand, from this folder

1. bump the version in five places, to the day: `pyproject.toml` says `2026.12.9b1`, and
   `crates/raiseattention/Cargo.toml`, `editors/zed/Cargo.toml`,
   `editors/zed/extension.toml` and `flake.nix` say `2026.12.9-beta.1`. then
   `cargo check`, and `cargo check` in `editors/zed`, so both `Cargo.lock`s follow
2. `./release.sh` builds the sdist and the wheels into `dist/`: macos arm64 and x86_64,
   linux x86_64 and aarch64 (manylinux2014, linked with zig), and windows x86_64. it
   refuses when the five versions disagree, and uploads nothing
3. `uv publish dist/*`
4. tag it `raiseattention-<version>` in cargo's spelling, `raiseattention-2026.12.9-beta.1`,
   and push the tag

the windows wheel is the one that's never run here. the `windows-wheel` jobs in CI build
it the same way on linux and run it on windows

## style

- lowercase, british, terse. no full stop at the end of a paragraph, a list item or a
  table cell
- comments say why, not what
- the python follows the [meadow](https://github.com/markjoshwel/python/tree/main/meadow) docstring format
  and `Path.joinpath`, never `/`
- versions are the day of release: `2026.12.9`, or `2026.12.9b1` for a beta, which cargo
  spells `2026.12.9-beta.1`
- small. if a feature needs a paragraph of explaining to someone using it, it's the
  wrong feature

## not done yet

- compiled extension modules that aren't in a `.pyras` file are silent. there's no
  "possible native exception"
- functions kept in a dict or list and called from there aren't followed, so they look
  like roots, which is right by accident. one handed to a parameter, or to a constructor
  that keeps it as `self._connect`, is followed where that's called, but only when it's
  handed over by name. a lambda, what a call returns, a dataclass's field, and an
  attribute that's bound anywhere else too, a subclass included, aren't
- loop and comprehension variables are typed only from an annotation of what's gone
  over: `list[X]`, `Iterator[X]`, `dict[K, V]` or `Mapping[K, V]` and its `items()`,
  `keys()` and `values()`, through `zip()`, `enumerate()` and `sorted()`.
  `list[tuple[A, B]]` is typed only at `demonic`, and a builtin's own methods,
  `lines.append()` or `", ".join()`, are placed only there. those and call results that
  aren't typed are most of what `check --unplaced` lists
- values are followed only inside one function, through assignment, lists, sets, tuples,
  comprehensions and loops. a raise that guards against a bug, a parse of data the
  program wrote itself, or anything that needs an argument followed into a function,
  appending in a loop, or a module's constants, is told all the same
- the language server's quick fixes declare and ignore, but don't catch. a handler's body
  is the person's to decide, and a bare `raise` in it lets the exception out again. a
  statement with no line that can end in a comment we'd read, like one whose only line
  has a `# type:` comment, gets no ignore fix, and a function whose body is on its `def`
  line gets no declare fix
- at `demonic`, `i < len(xs)` isn't enough for `xs[i]`, since nothing says i isn't
  negative, even when it's only ever 0 and `+= 1`. nor is a check of a value followed into
  a function it's handed to, as `path.relative_to(root)` in a closure over a walk of root
- only python 3.15's standard library is mined. 3.16 was at alpha 2 when this was written
- it's on PyPI as a beta, with wheels for macos, linux and windows. it isn't on
  crates.io or in zed's extensions
