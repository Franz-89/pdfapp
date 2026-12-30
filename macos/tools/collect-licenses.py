#!/usr/bin/env python3
"""Copies the license texts of everything that is inside a program we give out.

Usage: collect-licenses.py <repository> <folder> [--command-line | --linux | --windows]

For the Mac app: the worker, the bridge and the command line, on macOS. With --command-line, for
the command line and the worker on every system. With --linux, for the Linux app, the command line
and the worker; with --windows, the same for Windows. The Rust packages are those the programs are really made of, not the tools used to
build them. `cargo xtask licenses` runs this, and so do macos/build.sh and the Flatpak manifest.
"""

import json
import re
import shutil
import subprocess
import sys
from pathlib import Path

NAMES = re.compile(r"^(licen[sc]e|copying|copyright|notice|unlicense)", re.IGNORECASE)
MAC = ["aarch64-apple-darwin", "x86_64-apple-darwin"]
LINUX = ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"]
WINDOWS = ["x86_64-pc-windows-msvc", "aarch64-pc-windows-msvc"]
EVERY_SYSTEM = MAC + WINDOWS + LINUX
MIT = """MIT License

Copyright (c) {authors}

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and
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
OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
"""
# C libraries inside a package whose license is not in a file named like one.
OTHER_TEXTS = {"qpdf-sys": ["jpeg/README"]}
# Those that must never be left out, by package: a new version that moves them stops here.
EXPECTED = {"qpdf-sys": ["qpdf/LICENSE.txt", "qpdf/NOTICE.md", "zlib/LICENSE", "jpeg/README"]}

# What is not ours inside our own packages: the name to give it, and the folder with its license.
INSIDE_OURS = {"pdfapp-page": ("Liberation fonts 2.1.5", "fonts")}


def app_name(repository):
    """The name people see, from the one place where it is written."""
    core = (repository / "crates/pdfapp-core/src/lib.rs").read_text(encoding="utf-8")
    return re.search(r'^pub const APP_NAME: &str = "(.*)";$', core, re.MULTILINE).group(1)


def packages(manifest, root_name, targets):
    """The packages that end up in `root_name`, by id."""
    command = ["cargo", "metadata", "--locked", "--format-version", "1", "--manifest-path", str(manifest)]
    for target in targets:
        command += ["--filter-platform", target]
    data = json.loads(subprocess.run(command, check=True, capture_output=True).stdout)
    by_id = {package["id"]: package for package in data["packages"]}
    nodes = {node["id"]: node for node in data["resolve"]["nodes"]}

    waiting = [i for i, package in by_id.items() if package["name"] == root_name]
    found = {}
    while waiting:
        current = waiting.pop()
        if current in found:
            continue
        found[current] = by_id[current]
        for dependency in nodes[current]["deps"]:
            if any(kind["kind"] is None for kind in dependency["dep_kinds"]):
                waiting.append(dependency["pkg"])
    return found


def license_files(folder):
    """Also those of the C libraries whose sources are inside a package, such as zlib in qpdf."""
    for path in sorted(folder.rglob("*")):
        inside = path.relative_to(folder)
        if path.is_file() and NAMES.match(path.name) and not {"target", ".git"} & set(inside.parts):
            yield inside


def shared_text(package, out):
    """The standard text, for the packages that name their license without including it."""
    if "Apache-2.0" in package["license"]:
        # Every package under Apache has the same text: this one is always here.
        return "thiserror-*/LICENSE-APACHE.txt"
    if package["license"] == "MPL-2.0":
        shutil.copy(Path(__file__).parent / "MPL-2.0.txt", out)
        return "MPL-2.0.txt"
    if package["license"] == "MIT":
        name = f"MIT-{package['name']}.txt"
        authors = ", ".join(package["authors"]) or f"the authors of {package['name']}"
        (out / name).write_text(MIT.format(authors=authors), encoding="utf-8")
        return name
    sys.exit(f"{package['name']} is under {package['license']} and has no license text: add it here")


def main():
    repository, out = Path(sys.argv[1]).resolve(), Path(sys.argv[2])
    mode = sys.argv[3:]
    command_line, linux = mode == ["--command-line"], mode == ["--linux"]
    # The Windows packages have the app, the command line and the worker.
    windows = mode == ["--windows"]
    if mode and not (command_line or linux or windows):
        sys.exit(__doc__)
    out.mkdir(parents=True, exist_ok=True)
    shutil.copy(repository / "LICENSE", out / "LICENSE.txt")

    pdfium = repository / "vendor/pdfium"
    # copytree would take an empty folder without a word.
    if not any((pdfium / "licenses").iterdir()):
        sys.exit(f"{pdfium / 'licenses'} is empty")
    shutil.copytree(pdfium / "licenses", out / "PDFium", dirs_exist_ok=True)
    shutil.copy(pdfium / "LICENSE", out / "PDFium/LICENSE.txt")

    sysroot = subprocess.run(
        ["rustc", "--print", "sysroot"], cwd=repository, check=True, capture_output=True, text=True
    ).stdout.strip()
    shutil.copy(Path(sysroot) / "share/doc/rust/COPYRIGHT-library.html", out / "Rust-standard-library.html")

    targets = EVERY_SYSTEM if command_line else LINUX if linux else WINDOWS if windows else MAC
    found = packages(repository / "Cargo.toml", "pdfapp-worker", targets)
    # The command line is inside the Mac app and the Flatpak too.
    found.update(packages(repository / "Cargo.toml", "pdfapp-cli", targets))
    if linux:
        found.update(packages(repository / "linux/Cargo.toml", "pdfapp-linux", targets))
    elif windows:
        found.update(packages(repository / "Cargo.toml", "pdfapp-windows", targets))
    elif not command_line:
        found.update(packages(repository / "macos/ffi/Cargo.toml", "pdfapp-ffi", targets))
    missing = set(EXPECTED) - {package["name"] for package in found.values()}
    if missing:
        sys.exit(f"not among the packages: {', '.join(sorted(missing))}")
    rows, borrowed, inside = [], [], ""
    for package in sorted(found.values(), key=lambda package: package["name"]):
        if package["source"] is None:
            if package["name"] in INSIDE_OURS:
                name, folder = INSIDE_OURS[package["name"]]
                target = out / name.replace(" ", "-")
                target.mkdir(exist_ok=True)
                texts = Path(package["manifest_path"]).parent / folder
                shutil.copy(texts / "LICENSE", target / "LICENSE.txt")
                shutil.copy(texts / "AUTHORS", target / "AUTHORS.txt")
                inside += f"{name}, under the SIL Open Font License 1.1: see {target.name}/LICENSE.txt\n"
            continue  # Ours.
        name = f"{package['name']}-{package['version']}"
        source = Path(package["manifest_path"]).parent
        files = list(license_files(source))
        files += [Path(text) for text in OTHER_TEXTS.get(package["name"], [])]
        for text in EXPECTED.get(package["name"], []):
            if not (source / text).is_file():
                sys.exit(f"{name} has no {text}")
        for file in files:
            target = out / name / file.with_name(file.name if file.suffix else file.name + ".txt")
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(source / file, target)
        shared = None if files else shared_text(package, out)
        if shared and not any(out.glob(shared)):
            borrowed.append(shared)
        note = "" if files else f"  (the package has no license file: see {shared})"
        rows.append(f"{name}: {package['license']}  {package['repository'] or ''}{note}")

    # Looked at again: the text another package lends may come after the one that borrows it.
    for text in borrowed:
        if not any(out.glob(text)):
            sys.exit(f"no package brought {text}")

    (out / "README.txt").write_text(
        f"The licenses of the software inside this program. {app_name(repository)} itself is under 0BSD: see LICENSE.txt.\n\n"
        "This software is based in part on the work of the Independent JPEG Group.\n\n"
        "The Rust standard library: see Rust-standard-library.html\n"
        f"PDFium: https://pdfium.googlesource.com/pdfium/\n{inside}\n"
        "Rust packages, with the source code of each at its address or on https://crates.io:\n\n"
        + "\n".join(rows)
        + "\n",
        encoding="utf-8",
    )
    print(f"Licenses of {len(rows)} packages in {out}")


if __name__ == "__main__":
    main()
