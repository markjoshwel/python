# RaiseAttention for zed

starts `raiseattention lsp` for python files. the checker isn't bundled, so
[install the command](../../README.md#installation) first

## installing

it isn't in zed's extension list yet, so install it as a dev extension:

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

it runs alongside your other python language servers. to choose which ones run:

```json
{
  "languages": {
    "Python": {
      "language_servers": ["basedpyright", "ruff", "raiseattention"]
    }
  }
}
```

what it reports is set in the project's `pyproject.toml` (see the
[README](../../README.md#configuration))
