# Liuxing (lx) for Winc

Adds Liuxing (`.lx`) language support to [Winc](https://github.com/DEEIX-AI/Winc): syntax highlighting, snippets, the `lx lsp` language server, and toolbar/menu/palette commands for running, checking, testing, building and formatting lx files.

## What it provides

- **Language:** `.lx` files are highlighted as Liuxing with a Winc runtime `.syntax` grammar (keywords, comments including nested block comments, strings/templates, attributes, numbers, operators and type/function role hints).
- **Language server:** starts `lx lsp` for diagnostics, completion, hover, go-to-definition and the other LSP features Winc supports.
- **Commands:** Run File (`ctrl+alt+n`), Check File, Test File, Build File and Format File, on the plugin toolbar, in file/tab/editor menus and in the command palette.
- **Formatter:** uses `lx fmt` through Winc's formatter support (`{temp-file}`) so format-on-save can be enabled for lx.
- **Problem matching:** Check File prints compact `file:line:column: error[LXxxxx]: message` lines so Winc's problems panel can locate diagnostics from `lx check`.
- **Snippets:** reuses the lx snippets from the VSCode extension (`fn`, `main`, `struct`, `enum`, `match`, `iter`, `defer`, etc.).

## Requirements

- Winc 0.2.713 or newer (0.3.x tested) with the Plugins module enabled.
- `lx` on `PATH`. From the liuxing-lang repository root:

  ```sh
  ./lx.sh install
  ```

  The plugin does not download or install anything itself.

## Installation

For local development, build/install `lx`, then in Winc open **Settings → Plugins → Add Plugin** and choose this plugin folder (`extensions/winc-lx`), or load it as a development plugin. Enable it and approve starting `lx`.

To validate and package from the repository root:

```sh
winc plugin check extensions/winc-lx
winc plugin pack extensions/winc-lx -o /tmp/liuxing-lx.zip
```

The plugin folder layout is flat: `plugin.json`, `lx.syntax`, `locales/`, `snippets/`, `scripts/`, `README.md`, `CHANGELOG.md`, `LICENSE`. `plugin.json` must be directly in the selected folder; do not select a parent directory.

In Winc, open any `.lx` file and confirm the language is **Liuxing**. The plugin toolbar shows the lx commands when an lx document is active.

## Platforms

macOS, Linux and Windows. The Check File helper script uses `sh` on macOS/Linux; Windows uses `lx check` directly (LSP diagnostics still appear through `lx lsp`).

## License

[MIT + NO CLAUDE License (MITNC-1.0)](../../LICENSE) — MIT-style terms for everyone except Anthropic, PBC and its affiliates, agents and operated systems. Source-available, not OSI open source; see `LICENSE` for the full text.