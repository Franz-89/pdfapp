#!/usr/bin/env python3
"""Writes linux/flatpak/cargo-sources.json: what flatpak-builder downloads so that cargo can build
offline, from the two lockfiles of what goes in the package (the worker's and the app's).

    python3 linux/flatpak/cargo-sources.py           writes it again, after a lockfile changes
    python3 linux/flatpak/cargo-sources.py --check   fails when it is not up to date
"""

import json
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
OUTPUT = Path(__file__).with_name("cargo-sources.json")
LOCKFILES = ["Cargo.lock", "linux/Cargo.lock"]
REGISTRY = "registry+https://github.com/rust-lang/crates.io-index"
# `dest` is inside the folder of the build, and so is CARGO_HOME (see the manifest).
VENDOR = "cargo/vendor"
CONFIG = """[source.crates-io]
replace-with = "vendored-sources"

[source.vendored-sources]
directory = "/run/build/pdfapp/cargo/vendor"
"""


def crates():
    """Name, version and checksum of every package of crates.io in the lockfiles."""
    found = {}
    for lockfile in LOCKFILES:
        lock = tomllib.loads((ROOT / lockfile).read_text(encoding="utf-8"))
        for package in lock["package"]:
            source = package.get("source")
            if source is None:
                continue  # Ours.
            if source != REGISTRY:
                sys.exit(f"{lockfile}: {package['name']} comes from {source}, which this cannot fetch")
            key = (package["name"], package["version"])
            if found.setdefault(key, package["checksum"]) != package["checksum"]:
                sys.exit(f"{package['name']} {package['version']} has two checksums")
    return sorted(found.items())


def sources():
    for (name, version), checksum in crates():
        dest = f"{VENDOR}/{name}-{version}"
        yield {
            "type": "archive",
            "archive-type": "tar-gzip",
            "url": f"https://static.crates.io/crates/{name}/{name}-{version}.crate",
            "sha256": checksum,
            "dest": dest,
        }
        yield {
            "type": "inline",
            "contents": json.dumps({"package": checksum, "files": {}}),
            "dest": dest,
            "dest-filename": ".cargo-checksum.json",
        }
    yield {"type": "inline", "contents": CONFIG, "dest": "cargo", "dest-filename": "config.toml"}


def main():
    text = json.dumps(list(sources()), indent=1) + "\n"
    if sys.argv[1:] == ["--check"]:
        if not OUTPUT.is_file() or OUTPUT.read_text(encoding="utf-8") != text:
            sys.exit(f"{OUTPUT.name} does not match the lockfiles: run linux/flatpak/cargo-sources.py")
    elif sys.argv[1:]:
        sys.exit(__doc__)
    else:
        OUTPUT.write_text(text, encoding="utf-8")


if __name__ == "__main__":
    main()
