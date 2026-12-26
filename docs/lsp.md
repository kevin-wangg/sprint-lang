# Sprint Language Server (`sprint-lsp`)

`sprint-lsp` is a zero-dependency Language Server Protocol (LSP 3.17) server built directly on Sprint's lexer, parser, and semantic analyzer.

## Building

```sh
cargo build --release --bin sprint-lsp
```

The executable is at `target/release/sprint-lsp` (communicates over stdio JSON-RPC 2.0).

## Features

- **Live diagnostics** — syntax, type, mutability, `@memo` staleness, and strict method-parentheses errors on every edit (supports incremental `didChange`).
- **Hover** — inferred types for variables/parameters, full signatures + leading `///` docstrings for functions, structs, fields, and variables (`//` is treated as a normal comment), and reference docs for built-ins, methods, contest collections, and attributes.
- **Go to definition & Find references** — scope-aware jumps across variables, parameters, nested functions, structs, fields, methods, and built-in types/functions/methods (via synthesized `builtins.sp`).
- **Rename** — scope-aware symbol rename across the current file.
- **Context-aware completion** — dot completion (`a.`, `g[u].`, `arena.`, `Vec.`, `DSU.`, `HashMap.`, `MyVec.`) with `()` method insertion and field detection, `@` attribute completion (`@unchecked`, `@deep`, `@memo`), and in-scope identifiers + built-ins (retains last valid index mid-edit).
- **Signature help** — parameter hints and active parameter tracking inside `(...)` for user functions, struct methods, and built-ins.
- **Document formatting (`textDocument/formatting`)** — Rust-style (`rustfmt`) formatter with 4-space indentation, `} else {` / `} else if` normalization, lossless comment and literal preservation, and idempotent output.
- **Document symbols & Semantic tokens** — outline tree (structs with child fields/methods, functions, globals) and full semantic highlighting.

## Editor setup

### Neovim (0.11+ built-in `vim.lsp.config`)

```lua
vim.filetype.add({ extension = { sp = "sprint" } })

vim.lsp.config("sprint", {
  cmd = { "/path/to/sprint/target/release/sprint-lsp" },
  filetypes = { "sprint" },
  root_markers = { "Cargo.toml", ".git" },
})
vim.lsp.enable("sprint")
```

### Helix (`~/.config/helix/languages.toml`)

```toml
[[language]]
name = "sprint"
scope = "source.sprint"
file-types = ["sp"]
comment-token = "//"
language-servers = ["sprint-lsp"]

[language-server.sprint-lsp]
command = "/path/to/sprint/target/release/sprint-lsp"
```

### Emacs (`eglot`)

```elisp
(add-to-list 'eglot-server-programs
             '(sprint-mode . ("/path/to/sprint/target/release/sprint-lsp")))
```
