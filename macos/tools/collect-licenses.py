#!/usr/bin/env python3
"""Copies the license texts of everything that is inside the app.

Usage: collect-licenses.py <repository> <folder>

The Rust packages are those that the worker and the bridge are really made of on macOS: neither the tools used
to build them nor the packages of other systems.
"""

import json
import re
import shutil
import subprocess
import sys
from pathlib import Path

NAMES = re.compile(r"^(licen[sc]e|copying|copyright|notice|unlicense)", re.IGNORECASE)
TARGETS = ["aarch64-apple-darwin", "x86_64-apple-darwin"]


def packages(manifest, root_name):
    """The packages that end up in `root_name`, by id."""
    command = ["cargo", "metadata", "--locked", "--format-version", "1", "--manifest-path", str(manifest)]
    for target in TARGETS:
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
    sys.exit(f"{package['name']} is under {package['license']} and has no license text: add it here")


def main():
    repository, out = Path(sys.argv[1]).resolve(), Path(sys.argv[2])
    out.mkdir(parents=True, exist_ok=True)
    shutil.copy(repository / "LICENSE", out / "LICENSE.txt")

    pdfium = repository / "vendor/pdfium"
    shutil.copytree(pdfium / "licenses", out / "PDFium", dirs_exist_ok=True)
    shutil.copy(pdfium / "LICENSE", out / "PDFium/LICENSE.txt")

    found = packages(repository / "Cargo.toml", "pdfapp-worker")
    found.update(packages(repository / "macos/ffi/Cargo.toml", "pdfapp-ffi"))
    rows = []
    for package in sorted(found.values(), key=lambda package: package["name"]):
        if package["source"] is None:
            continue  # Ours.
        name = f"{package['name']}-{package['version']}"
        source = Path(package["manifest_path"]).parent
        files = list(license_files(source))
        for file in files:
            target = out / name / file.with_name(file.name if file.suffix else file.name + ".txt")
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(source / file, target)
        note = "" if files else f"  (the package has no license file: see {shared_text(package, out)})"
        rows.append(f"{name}: {package['license']}  {package['repository'] or ''}{note}")

    (out / "README.txt").write_text(
        "The licenses of the software inside this app. The app itself is under 0BSD: see LICENSE.txt.\n\n"
        "PDFium: https://pdfium.googlesource.com/pdfium/\n\n"
        "Rust packages, with the source code of each at its address or on https://crates.io:\n\n"
        + "\n".join(rows)
        + "\n",
        encoding="utf-8",
    )
    print(f"Licenses of {len(rows)} packages in {out}")


if __name__ == "__main__":
    main()
