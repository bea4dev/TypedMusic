# TypedMusic for VS Code

The TypedMusic language server (`typed-music lsp`) in VS Code, plus playback
highlighting: while a song plays, the notes sounding light up in their own track's
colour, and so do the chord symbols the accompaniment plays.

## Features

- Diagnostics as you type, quick fixes for `?` placeholders, hover, go to definition,
  references, rename, completion, signature help, outline, semantic highlighting,
  inlay hints (inferred types, chord degrees) and formatting (on save by default).
- `▶ Run` over `main` and `▶ Play` over every `chords` / `phrase` constant.
- While playing: highlights that follow the music (and your edits), the bar and beat
  in the status bar (click it to stop). The editor can scroll along with the first
  track: off by default, `TypedMusic: Toggle Following the Playback` or
  `typedMusic.playback.follow` turns it on.

| Command | Key |
| --- | --- |
| TypedMusic: Run | `Ctrl+F5` |
| TypedMusic: Play a Constant… | `Alt+F5` |
| TypedMusic: Stop | `Shift+F5` |
| TypedMusic: Fetch the Packages | |
| TypedMusic: Restart the Language Server | |

A project with a `typed-music.toml` imports packages as `@name/module`. When they are
not fetched yet, the import is marked and its quick fix (or `TypedMusic: Fetch the
Packages`) runs `typed-music fetch`.

## The server

`typedMusic.server.path` names the binary. Left empty, the extension uses the debug
build of the checkout it was built from, then that checkout's release build, then
`typed-music` on `PATH`. Run `TypedMusic: Restart the Language Server` after
rebuilding.

## Colours

The highlights are theme colours: `typedMusic.playback.track1` to `track4` (with
`…Border`) and `typedMusic.playback.chord` / `chordBorder`. Override them in
`workbench.colorCustomizations`.

## Building

```sh
npm install
npm test               # unit tests
npm run test:vscode    # inside VS Code; headless: xvfb-run -a npm run test:vscode
                       # (on NixOS set VSCODE to the Electron binary, lib/vscode/code)
npm run package        # typed-music.vsix
code --install-extension typed-music.vsix
```
