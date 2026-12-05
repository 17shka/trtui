# trtui

TUI Translation Editor for json, csv, yaml, toml, ftl

Runs both in the terminal (desktop) and in the browser (WebAssembly).

## Desktop

```sh
cargo run
```
```sh
cargo run -- path/to/locale
```

## Interface strings

`o` offers four sources: a new empty catalog, a file, a folder, or the strings
the editor's own interface is translated with. The last one is read from
rust-i18n, which is compiled into the binary — the `locales/` folder is never
touched. The catalog opens without a path, so saving it asks for a new file
instead.

## Web

Install the WebAssembly target and the Trunk bundler once:

```sh
rustup target add wasm32-unknown-unknown
cargo install --locked trunk
```

Then serve the app locally or build the static site:

```sh
trunk serve
```
```sh
trunk build --release
```

The site is written to `dist/`.

### Rendering backends

Press `b` to switch the rendering backend: `webgl2` (default), `canvas` or
`dom`. The choice is made while the editor is open — the document stays in
memory, the page is simply redrawn by the new backend, and the menu opens on
the backend that is running now. A backend the browser cannot provide falls
back to the next one, with a note in the status line.

### Files in the browser

Opening and saving work the same way as on the desktop: `o` offers a new empty
catalog, a file, a whole folder or the built-in interface strings, `s` writes
the catalog in the chosen format.

- Opening a folder uses the browser's folder picker; the files of the folder are
  read into the page and edited exactly like a folder opened on the desktop.
- Saving downloads the file the catalog was saved to; a format without a
  combined form downloads one file per language. The browser decides where the
  file goes, so no path is asked for there — that dialog exists only on the
  desktop.
- Autosave is desktop-only — in the browser the file is written on an explicit
  save, and it lives in the page's memory for the session.
