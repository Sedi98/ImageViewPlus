# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

ImageViewPlus is a desktop image viewer and editor in Rust (edition 2024, pinned nightly) on GPUI
Kit and wgpu. `README.md` covers features, build prerequisites and releasing; `CONTRIBUTING.md`
covers the contribution rules.

## Commands

```sh
cargo run --release -p iv-app -- path/to/picture.png
cargo clippy --workspace --all-targets -- -D warnings    # exactly what CI runs
cargo test --workspace
cargo test -p iv-view                                    # one crate
cargo test -p iv-shell --test ui <name_substring>        # UI tests (crates/iv-shell/tests/ui.rs)
cargo test -p iv-codecs <name_substring> -- --nocapture  # one unit test
python tools/package.py [format ...]                     # formats are listed in its docstring
python tools/release_notes.py --check v0.1.0             # tag, Cargo version and CHANGELOG agree
```

On Linux without a GPU (WSL, CI) set `VK_DRIVER_FILES` to Mesa's `lvp_icd*.json`, or parallel UI
tests crash.

Real-window checks (Windows): `tools/ui.ps1` drives the release build by posting messages to its
window, `tools/shoot-all.ps1` screenshots every file in `test-files/` (fetched by
`tools/fetch-test-files.py`), and `tools/shots.py sheet|diff` reviews the shots.

## Architecture

One crate per responsibility under `crates/`. `iv-core` defines the shared types and traits
(`PixelBuffer`, `Decoder`/`Decoders`, `PrintBackend`, `FileTrash`, errors); the logic crates depend
on it and stay free of GPUI. `iv-shell` is the only UI crate and wires everything together;
`iv-app` just loads the config and opens the window.

**Opening a picture.** `ViewerShell` requests a load; `iv-shell/src/loader.rs` reads, decodes,
scans the folder, measures HDR levels and builds the mip pyramid on a worker thread. Each request
bumps `load_seq`, so superseded results are dropped, and a failed load keeps the current picture.

**Decoders** are tried in the order they are added in `iv-codecs/src/lib.rs`
(SVG, float, HDR PNG, JPEG XL, raster). A decoder returns `Error::Unsupported` to pass the file on;
any other error is final and shown to the user.

**Drawing.** GPUI does not host the wgpu renderer. `iv-view` computes the viewport (zoom, pan, fit),
`iv-tile` holds the tiled pyramid, `iv-render` draws into an offscreen texture, and
`iv-shell/src/canvas_surface.rs` reads it back as a BGRA frame, composites the background and
applies the monitor's ICC transform before handing GPUI an image.

**Pixels.** Pictures are RGBA8 or float (HDR). Float pictures are tone-mapped by `iv-hdr`, mirrored
in `iv-render/src/shader.wgsl`: keep the two in agreement. `iv-shell/src/displayed.rs` produces the
8-bit picture "as seen", which color picking, resize, save, copy and print work on.

**Interface language.** Every text the user reads is a key of `locales/<code>.json`, looked up
with `iv_i18n::t` / `tf` (GPUI-free, so the logic crates use it too). `iv-i18n/build.rs` embeds
whatever files the folder holds: a language is added or edited without touching code. Ids and names
written to `config.json` stay English.

**Editing.** The operations are pure functions in `iv-tools`. In the shell each has a state module
and a panel (`enhancing.rs` / `enhance_panel.rs`, and likewise for stylize, repair, resize,
markup).

**Printing.** `iv-print` plans pages, `iv-print-render` draws them, `iv-pdf` writes the PDF, and
`iv-print-win` or `iv-print-cups` sends it to a printer.

## Changes that span several places

- **A new text:** its key in `locales/en.json` and in every other file there; the `iv-i18n` tests
  fail on a missing, unused or differently filled key.
- **A new command:** `ACTIONS` in `iv-keys` (id, `action.<id>` text key and default keys), the GPUI action in
  `iv-shell/src/actions.rs`, then `iv-shell/src/menu.rs`, whose test requires every action to be in
  the "..." menu or in its `elsewhere` list. The settings window lists it automatically.
- **A new file format:** the decoder and its registration in `iv-codecs`, plus the file
  associations in `tools/packaging/installer.nsi` and `imageviewplus.desktop`.
- **A new dependency:** `tools/notices.py` stops packaging on a license that is not accepted, and
  code of others bundled inside a crate must be listed in its `INSIDE` table by hand.

## Rules

- `unsafe` is forbidden; the only exception is the FFI module of `iv-display-win`.
- Dependencies are permissive and codecs pure Rust. No HEIC, AVIF or camera RAW.
- Some formats and algorithms were removed or avoided for patent reasons. Before changing HDR
  transfer functions, object removal, auto enhance or the filters, read the record in
  `tasks/todo.md`.
- Before UI work, use the `gpui-kit` and `gpui-kit-design-guides` skills. UI text comes from
  `locales/`, colors come from theme tokens only, and light and dark themes must both work.
- `tasks/todo.md` is the local work log (in Azerbaijani, ignored by git). Never add it to a commit.

## Repository

`main` requires a pull request with green `check (linux)`, `check (windows)` and `check (macos)`
jobs, resolved conversations and linear history (no approval needed); the admin can push directly. Pushing a `v*` tag publishes a release
(`.github/workflows/release.yml`), and so it needs the owner's go-ahead.

Do not add `Co-Authored-By: Claude` or any other Claude attribution to commit messages or pull
request descriptions.
