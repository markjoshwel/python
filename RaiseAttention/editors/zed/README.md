# RaiseAttention for zed

starts `raiseattention lsp` for python files. the extension holds no checker of its own,
so [install the command](../../README.md#installation) first

## installing

it isn't in zed's extensions yet, so it goes in as a dev extension:

1. open the command palette and run `zed: install dev extension`
2. pick this directory

zed builds it, which needs rust from [rustup](https://rustup.rs)

## settings

if `raiseattention` isn't on your `PATH`:

```json
{
  "lsp": {
    "raiseattention": {
      "binary": { "path": "/path/to/raiseattention", "arguments": ["lsp"] }
    }
  }
}
```

it runs beside whichever python language servers you already have. to choose which run:

```json
{
  "languages": {
    "Python": {
      "language_servers": ["basedpyright", "ruff", "raiseattention"]
    }
  }
}
```

what's told, and how much, is set in the project's `pyproject.toml`: see the
[README](../../README.md#configuration)
