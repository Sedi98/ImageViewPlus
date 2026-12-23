# Security policy

## Supported versions

Only the latest version of the code receives fixes.

## Reporting a vulnerability

Please do not open a public issue. Use GitHub's private vulnerability reporting: the repository's
**Security** tab, then **Report a vulnerability**.

Describe the problem, the version or commit, the operating system, and the steps or the file that
reproduce it. You will be answered in the report itself.

## Scope

ImageViewPlus opens files that may come from anyone, so the decoding and processing of pictures is
the main thing to look at: crashes, hangs, excessive memory use or code execution caused by a
crafted file. Running external tools and sending pages to printers are also in scope.

The project's own crates forbid `unsafe` (except one small Windows FFI module), but the
dependencies contain `unsafe` code, and a flaw in one of them is still worth reporting here.
