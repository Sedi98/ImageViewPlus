"""The licences of what a build of the program contains, as one text.

Used by package.py. A licence that asks nothing beyond its notice is accepted; anything else
stops the packaging. Only the licence a package declares is checked: code of others carried inside
a package is not found by itself, it is listed by hand in INSIDE.
"""
import json
import pathlib
import subprocess

# what may be shipped inside an MIT program; MPL-2.0 is per file and asks only for the source link
ACCEPTED = {
    "0BSD", "Apache-2.0", "Apache-2.0 WITH LLVM-exception", "BSD-2-Clause", "BSD-3-Clause", "BSL-1.0",
    "CC0-1.0", "ISC", "MIT", "MIT-0", "MPL-2.0", "Unicode-3.0", "Unlicense", "Zlib",
}
NAMES = ("LICENSE", "LICENCE", "COPYING", "UNLICENSE", "NOTICE", "COPYRIGHT")

# code of others carried inside a package, whose terms its own licence field does not name
INSIDE = {
    "freetype-sys": ["freetype2/docs/FTL.TXT"],
    "regex-syntax": ["src/unicode_tables/LICENSE-UNICODE"],
    "tracing-core": ["src/spin/LICENSE"],
    "wayland-protocols": ["protocols/COPYING"],
    "wayland-protocols-plasma": ["plasma-wayland-protocols/COPYING.LIB"],
}

MIT = """Permission is hereby granted, free of charge, to any person obtaining a copy of this software and
associated documentation files (the "Software"), to deal in the Software without restriction,
including without limitation the rights to use, copy, modify, merge, publish, distribute,
sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or
substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT
NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND
NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT
OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE."""

BSD3 = """Redistribution and use in source and binary forms, with or without modification, are permitted
provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this list of conditions
   and the following disclaimer.
2. Redistributions in binary form must reproduce the above copyright notice, this list of
   conditions and the following disclaimer in the documentation and/or other materials provided
   with the distribution.
3. Neither the name of the copyright holder nor the names of its contributors may be used to
   endorse or promote products derived from this software without specific prior written
   permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND ANY EXPRESS OR
IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND
FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR
CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER
IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT
OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE."""


CREDITS = [
    ("freetype-sys", """
Portions of this software are copyright (c) The FreeType Project (https://freetype.org), used under
the FreeType License. All rights reserved.
"""),
    ("wayland-protocols-plasma", """
The bindings of the KDE Wayland protocols are generated from interface descriptions that are under
the GNU Lesser General Public License 2.1 or later; they are at
https://invent.kde.org/libraries/plasma-wayland-protocols.
"""),
]


def accepted(expression):
    """Whether the SPDX expression can be met with accepted licences only."""
    tokens = expression.replace("/", " OR ").replace("(", " ( ").replace(")", " ) ").split()
    at = 0

    def either():
        nonlocal at
        result = both()
        while at < len(tokens) and tokens[at] == "OR":
            at += 1
            other = both()
            result = result or other
        return result

    def both():
        nonlocal at
        result = one()
        while at < len(tokens) and tokens[at] == "AND":
            at += 1
            other = one()
            result = result and other
        return result

    def one():
        nonlocal at
        if tokens[at] == "(":
            at += 1
            result = either()
            at += 1
            return result
        name = tokens[at]
        at += 1
        if at < len(tokens) and tokens[at] == "WITH":
            name = f"{name} WITH {tokens[at + 1]}"
            at += 2
        return name in ACCEPTED

    return either()


def shipped(cargo, repo, target):
    """The packages of other people that `iv-app` links, for `target`."""
    meta = json.loads(subprocess.check_output(
        [cargo, "metadata", "--format-version", "1", "--locked", "--filter-platform", target], cwd=repo))
    packages = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    todo = [i for i, p in packages.items() if p["name"] == "iv-app"]
    seen = set()
    while todo:
        current = todo.pop()
        if current in seen:
            continue
        seen.add(current)
        todo += [d["pkg"] for d in nodes[current]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
    ours = set(meta["workspace_members"])
    return sorted((packages[i] for i in seen - ours), key=lambda p: (p["name"], p["version"]))


def notices(cargo, repo, target):
    packages = shipped(cargo, repo, target)
    refused = [f"{p['name']} {p['version']}: {p['license']}" for p in packages
               if not p["license"] or not accepted(p["license"])]
    if refused:
        raise SystemExit("licences that need a decision before shipping:\n  " + "\n  ".join(refused))

    listing, texts, apache = [], {}, None
    for p in packages:
        name = f"{p['name']} {p['version']}"
        source = p["repository"] or f"https://crates.io/crates/{p['name']}/{p['version']}"
        listing.append(f"{name} | {p['license']} | {source}")
        folder = pathlib.Path(p["manifest_path"]).parent
        files = sorted(f for f in folder.iterdir() if f.is_file() and f.name.upper().startswith(NAMES))
        inside = [folder / path for path in INSIDE.get(p["name"], [])]
        for file in inside:
            text = file.read_text(encoding="utf-8", errors="replace").replace("\r\n", "\n").strip()
            texts.setdefault(text, []).append(f"{name} ({file.relative_to(folder).as_posix()})")
        for file in files:
            text = file.read_text(encoding="utf-8", errors="replace").replace("\r\n", "\n").strip()
            texts.setdefault(text, []).append(f"{name} ({file.name})")
            if apache is None and "Apache License" in text and "TERMS AND CONDITIONS" in text:
                apache = text
        if not files:
            holder = "Copyright (c) " + (", ".join(p["authors"]) or f"the {p['name']} authors")
            if "MIT" in p["license"]:
                texts.setdefault(f"{holder}\n\n{MIT}", []).append(f"{name} (MIT)")
            elif "BSD-3-Clause" in p["license"]:
                texts.setdefault(f"{holder}\n\n{BSD3}", []).append(f"{name} (BSD-3-Clause)")
            elif "Apache-2.0" in p["license"]:
                texts.setdefault("APACHE", []).append(f"{name} (Apache-2.0)")
            else:
                raise SystemExit(f"{name} has no licence file and no text here for {p['license']}")
    if "APACHE" in texts:
        if apache is None:
            raise SystemExit("no copy of the Apache licence among the packages")
        texts.setdefault(apache, []).extend(texts.pop("APACHE"))

    rule = "\n" + "=" * 90 + "\n"
    head = f"""ImageViewPlus contains the software listed below, each under its own licence.
Where a package offers a choice of licences, any of them may be followed; self_cell is used under
Apache-2.0. option-ext is under the Mozilla Public License 2.0 and is used unchanged; its source is
at https://crates.io/crates/option-ext. The program also contains the Rust standard library
(MIT OR Apache-2.0, https://github.com/rust-lang/rust).
""" + "".join(line for package, line in CREDITS if any(p["name"] == package for p in packages)) + "\n" + "\n".join(listing)
    body = [f"Applies to: {', '.join(names)}\n\n{text}" for text, names in texts.items()]
    return head + rule + rule.join(body) + "\n"
