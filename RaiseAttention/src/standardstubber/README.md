# standardstubber

mines python's documentation for what the standard library raises

it writes `stdlib-3.15.pyras`, one of the knowledge files
[RaiseAttention](../../README.md) reads. it isn't published anywhere, and you only need
it when a new python comes out

## usage

it needs the unpacked source of the same python that runs it:

```text
cd src/standardstubber
python3.15 -m standardstubber /path/to/Python-3.15.2 -o ../../crates/raiseattention/knowledge/stdlib-3.15.pyras
```

without `-o` it prints the file instead

## what it does

- **the modules** are `sys.stdlib_module_names`

- **the classes** come from importing every standard library module and recording each
  exception class, its bases, and its aliases (`socket.timeout` is `TimeoutError`)

- **the raises** come from the documentation in `Doc/library` and `Doc/builtins`. for
  every function, method and class there, each sentence that says something is raised
  and names it with an `:exc:` role counts. sentences that say it's no longer raised, or
  caught, or raised instead of something else, don't

- **what used to be raised** comes from `versionchanged` notes, written as `before 3.13`.
  this is only done where a note says it's no longer raised, or names what's raised
  instead. a note that only says it was raised before could mean it still is, and one
  that says it's now an alias means it was only renamed

the documentation says a lot about `TypeError` and `ValueError` on bad arguments, and
sometimes misses what matters. so the mined file is a starting point, and
[`curated.pyras`](../../crates/raiseattention/knowledge/curated.pyras) is read after it
to correct it

[docs/PYRAS.md](../../docs/PYRAS.md) is the format it writes

## why it reads the documentation

reading cpython's C source to guess what each function could raise gives thousands of
entries that mostly say `TypeError`, which is true but no use (see
[docs/MODEL.md](../../docs/MODEL.md))

the documentation is written by people who know which exceptions a caller should care
about

## licence

free and unencumbered software released into the public domain, or under the BSD Zero
Clause License where that isn't possible. see [LICENCING](../../LICENCING)
