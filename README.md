# ImageViewPlus

A desktop image viewer and editor written in Rust, built on
[GPUI Kit](https://crates.io/crates/gpui-kit) and [wgpu](https://wgpu.rs). It opens a picture,
steps through the rest of its folder, and covers the everyday edits and printing without leaving
the window. All image codecs are pure Rust.

Downloads are on the repository's **Releases** page: installers and archives for Windows, macOS
and Linux, with SHA-256 checksums. Windows and macOS builds are not signed by a registered
developer, so both systems warn on the first start.

## Formats

| | Formats |
|---|---|
| Open | BMP, GIF, JPEG, PNG and APNG, WebP, JPEG XL, SVG, Radiance HDR, OpenEXR |
| Save | PNG, JPEG, BMP, WebP (lossless) |
| Print to | An installed printer, or a PDF file |

## Features

- **Viewing:** zoom and pan, large pictures drawn in tiles, animation playback with frame
  stepping, folder navigation in natural name order, filmstrip, slideshow, full screen, a
  projector window for a second screen, image information, color picker.
- **Color and HDR:** embedded ICC profiles are converted to sRGB; on Windows the monitor's ICC
  profile is applied to the picture. HDR pictures (OpenEXR, Radiance, HLG) are tone-mapped to SDR
  (Reinhard or Filmic, with exposure).
- **Editing:** crop, straighten, rotate, flip, resize, adjustments (brightness, exposure, contrast,
  highlights, shadows, saturation, warmth, tint, sharpness), filters, object removal ("Repair"),
  pen markup, undo and redo, compare with the original.
- **Printing:** paper size, several pictures per page, photo print sizes, contact sheet,
  orientation, margins and a preview.
- **Files:** copy the picture, show it in the file manager, delete to the recycle bin or trash, open
  it with a configured external program.
- **Appearance:** follows the system's light or dark theme, or stays with the one chosen in the
  settings.

## Platforms

| Platform | State |
|---|---|
| Windows (x86-64) | Main platform. |
| Linux (x86-64) | Builds and passes its tests. Tried only under WSLg (Ubuntu 26.04) in X11 mode, not on a native desktop; keyboard and mouse under Wayland are untested. |
| Linux (ARM64) | Packaged by the release workflow; not tried on a device. |
| macOS (Intel, Apple silicon) | Packaged by the release workflow; not tried on a Mac. |

A GPU with a working Vulkan driver is preferred; if there is none, the other backends wgpu offers
are tried.

## Build from source

You need [rustup](https://rustup.rs). The toolchain is a pinned nightly; `rust-toolchain.toml`
selects it and rustup installs it on the first build.

**Windows:** also install the Microsoft C++ Build Tools (the MSVC linker and the Windows SDK).

**Linux** (Ubuntu package names):

```sh
sudo apt install build-essential pkg-config libfontconfig1-dev libfreetype-dev \
    libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libvulkan1 mesa-vulkan-drivers
```

Printing needs CUPS (`cups-client`), and the file dialogs need an XDG desktop portal (for example
`xdg-desktop-portal-gtk`).

Then, in the project folder:

```sh
cargo run --release -p iv-app -- path/to/picture.jpg
```

The path is optional. The release program is `target/release/imageviewplus`
(`imageviewplus.exe` on Windows).

## Keyboard shortcuts

| Action | Keys |
|---|---|
| Open file | `Ctrl+O` |
| Previous / next image | `Left`, `PageUp` / `Right`, `PageDown` |
| Zoom in / out | `Ctrl+=` or `Ctrl++` / `Ctrl+-` |
| Fit to window / actual size | `Ctrl+0` / `Ctrl+1` |
| Pan | `Shift` + arrow keys |
| Full screen | `F11` |
| Slideshow | `F5` |
| Projector window | `F9` |
| Filmstrip | `Ctrl+T` |
| Image info | `Ctrl+I` |
| Color picker | `Ctrl+Shift+C` |
| Play or pause animation | `Space` |
| Previous / next frame | `,` / `.` |
| Crop / resize | `Ctrl+Shift+X` / `Ctrl+Shift+R` |
| Rotate right / left | `Ctrl+R` / `Ctrl+L` |
| Undo / redo | `Ctrl+Z` / `Ctrl+Y` |
| Save the edit / save as | `Ctrl+S` / `Ctrl+Shift+S` |
| Copy image | `Ctrl+C` |
| Print | `Ctrl+P` |
| Delete image | `Delete` |
| Show in file manager | `Ctrl+Shift+F` |
| Run the first external tool | `Ctrl+Shift+E` |
| Settings | `Ctrl+,` |

Shortcuts can be changed in the settings window or in `config.json`.

## Settings

Settings are kept in `config.json`:

| System | Folder |
|---|---|
| Windows | `%APPDATA%\ImageViewPlus` |
| Linux | `$XDG_CONFIG_HOME/ImageViewPlus`, else `~/.config/ImageViewPlus` |
| macOS | `~/Library/Application Support/ImageViewPlus` |

**Portable mode:** put an empty file named `.ivportable` beside the program, and the settings are
kept in that folder.

**Language:** the program speaks the system's language: Arabic, Azerbaijani, Chinese (Simplified
and Traditional), Dutch, English, French, German, Hindi, Indonesian, Italian, Japanese, Korean,
Polish, Portuguese, Russian, Spanish, Thai, Turkish, Ukrainian or Vietnamese. To change a text or add
a language without rebuilding, put a `<code>.json` file (as in [`locales/`](locales/)) in a
`locales` folder beside `config.json`; it may hold only the texts that change. The environment
variable `IMAGEVIEWPLUS_LANG=de` forces a language.

**External tools** are listed in `config.json`; `{file}` stands for the current file:

```json
{
  "externalTools": [
    { "id": "editor", "name": "My editor", "executable": "/path/to/editor", "arguments": "{file}" }
  ]
}
```

## Limitations

- No HDR output: HDR pictures are shown tone-mapped on every screen. PQ (ST 2084) pictures are not
  opened.
- Colors are converted to sRGB when a picture is opened, so wide gamut is not preserved on screen.
- HEIC, AVIF and camera RAW files are not supported.
- Pictures are saved with 8 bits per channel, edited HDR pictures included.
- WebP is written lossless only.
- Text inside SVG files (`<text>`) is not drawn.
- Arabic is shown with the left-to-right layout, and the standard menus of text fields are not
  translated into every language.
- An animation or a picture with more than 8 bits per channel is not overwritten in place.
- macOS: pictures opened from Finder are not received; open them from the program or pass the path
  on the command line.
- Flatpak and Snap run sandboxed: printing, external tools and the trash may behave differently.
- A 16K HDR or EXR picture takes about 1.5 GB of memory while open.

## Development

```sh
cargo test --workspace
cargo clippy --workspace --all-targets
```

The workspace is split into one crate per responsibility:

| Crate | Responsibility |
|---|---|
| `iv-app` | The executable: configuration loading and the main window |
| `iv-shell` | The user interface |
| `iv-core` | Pixel buffers, decoder interface, errors |
| `iv-codecs` | Opening and saving image formats |
| `iv-color`, `iv-hdr` | ICC conversion, tone mapping |
| `iv-view`, `iv-tile`, `iv-render` | Zoom and pan, tiled pyramid, GPU rendering |
| `iv-tools` | Editing operations |
| `iv-print`, `iv-print-render`, `iv-pdf` | Page layout, page drawing, PDF writing |
| `iv-print-win`, `iv-print-cups` | Sending pages to a Windows or CUPS printer |
| `iv-config`, `iv-keys`, `iv-sort`, `iv-trash` | Settings, shortcuts, file order, recycle bin |
| `iv-display-win` | The monitor's color profile (Windows) |

### Packages and releases

```sh
python tools/package.py            # every format of this system
python tools/package.py tar deb    # or only some
```

Packages are written to `dist/`. The formats and the tools each one needs are listed at the top of
[tools/package.py](tools/package.py). The script stops if a dependency's declared license is not on
its accepted list.

To publish a release:

1. Set `version` in `Cargo.toml` (and run `cargo check` so `Cargo.lock` follows).
2. Add a `## [x.y.z]` section to [CHANGELOG.md](CHANGELOG.md); it becomes the release text.
3. Commit, then push the tag: `git tag vx.y.z && git push origin vx.y.z`.

The [release workflow](.github/workflows/release.yml) builds all packages and publishes the GitHub
release with the changelog section, a download table and `SHA256SUMS.txt`. Starting the workflow by
hand builds the packages without publishing.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). To report a vulnerability, see [SECURITY.md](SECURITY.md).
Changes are listed in [CHANGELOG.md](CHANGELOG.md).

## License

ImageViewPlus is released under the [MIT License](LICENSE).

Its dependencies keep their own licenses. `tools/package.py` puts their notices into every package,
in `THIRD-PARTY-NOTICES.txt` (gzipped, under `share/doc/imageviewplus/`, on Linux).
