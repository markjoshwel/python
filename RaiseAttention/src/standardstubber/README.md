# standardstubber

what the standard library raises, by its own account

it writes `stdlib-3.15.pyras`, one of the files
[RaiseAttention](../../README.md) knows what raises from. it isn't published anywhere,
and you only need it when a new python comes out

## usage

it needs the source of the same python that runs it, unpacked:

```text
cd src/standardstubber
python3.15 -m standardstubber /path/to/Python-3.15.2 -o ../../crates/raiseattention/knowledge/stdlib-3.15.pyras
```

without `-o` it prints the file instead

## what it does

- **the modules** are `sys.stdlib_module_names`, so importing one can't fail
- **the classes** come from importing every standard library module and noting each
  exception class, its bases, and the other names it goes by (`socket.timeout` is
  `TimeoutError`)
- **the raises** come from the documentation in `Doc/library` and `Doc/builtins`. for
  every function, method and class described there, each sentence that says something
  is raised and names it with an `:exc:` role counts. sentences that say it's no longer
  raised, or caught, or raised instead of something else, don't
- **what used to be raised** comes from `versionchanged` notes, as `before 3.13`, but
  only where a note says it's no longer raised, or names what's raised in its place. a
  note that only says it was raised before may mean it still is, and one that says it's
  an alias now says it was only renamed

the documentation says a lot about `TypeError` and `ValueError` on bad arguments, and
not always what matters. so the mined file is the floor, and
[`curated.pyras`](../../crates/raiseattention/knowledge/curated.pyras) is read after it
to put right what it gets wrong

[docs/PYRAS.md](../../docs/PYRAS.md) is the format it writes

## why not stubs?

the old standardstubber read cpython's C source to guess what each function could
raise, and made thousands of stubs that mostly said `TypeError`. true, and no help: see
[docs/MODEL.md](../../docs/MODEL.md). the documentation is written by people who know
which exceptions a caller ought to care about, which is the thing wanted

## licence

free and unencumbered software released into the public domain, or under the BSD Zero
Clause License where that isn't possible. see [LICENCING](../../LICENCING)
