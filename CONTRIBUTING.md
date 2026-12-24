# Contributing to ImageViewPlus

Thank you for helping. Bug reports, fixes and features are welcome. For a large change, please open
an issue first so the approach can be agreed before you write it.

## Reporting a bug

Include the operating system, the GPU, what you did, what you expected and what happened. If a
particular file causes the problem, attach it if you have the right to share it. For security
problems use the private route in [SECURITY.md](SECURITY.md) instead of a public issue.

## Setting up

Building is described in the [README](README.md#build-from-source).

Before sending a pull request, both of these must pass without failures or warnings. CI runs them on
Linux, Windows and macOS, and a pull request cannot be merged until all three are green:

```sh
cargo test --workspace
cargo clippy --workspace --all-targets
```

On a Linux system without a GPU (WSL, a container), point Vulkan at Mesa's software driver before
running the tests, or the UI tests can crash:

```sh
export VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.json
```

Optional helpers:

- `python tools/fetch-test-files.py` downloads public sample pictures into `test-files/` (not
  committed). They have their own licenses; do not add them to the repository.
- `tools/ui.ps1` and `tools/shoot-all.ps1` (Windows) drive the built program and take window
  shots; `tools/shots.py` compares them and needs Pillow.

## Rules

- **No `unsafe`.** The workspace forbids it. The only exception is the FFI module of
  `iv-display-win`.
- **One responsibility per module and crate.** Keep GPU and UI types out of the logic crates.
- **Tests with the change.** A bug fix comes with a test that fails without it.
- **Texts:** nothing the user reads is written in the code: add a key to `locales/en.json` and to
  the other files there.
- **Languages:** to add one, copy `locales/en.json` to `locales/<code>.json` (`sv`, `pt-BR`) and
  translate the values; no code changes. Keep `{name}` placeholders as they are.
- **UI:** colors come from theme tokens only; check both the light and the dark
  theme.
- **Dependencies** must be under a permissive license (MIT, Apache-2.0, BSD, Zlib and the like). No
  GPL, LGPL or AGPL crates. `python tools/package.py` checks the declared licenses.
- **Codecs** are pure Rust; nothing that needs a native C or C++ library.
- **Patents:** do not add formats or algorithms that are covered by active patents, or whose patent
  status you cannot establish. If in doubt, ask in an issue first.
- **Original work:** submit only code, icons and other assets that you wrote or are allowed to
  license under MIT. Do not copy from projects with incompatible licenses.

## License of contributions

By contributing you agree that your contribution is licensed under the [MIT License](LICENSE).
