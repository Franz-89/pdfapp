#!/usr/bin/env python3
"""Uses the command line of an unpacked archive as a person would, away from the repository.

Usage: cli_smoke.py <folder of the program> [--image IMAGE]

With --image the program runs in a new container of that image, with nothing installed in it.
"""

import argparse
import json
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path


def pdf(pages):
    """A small document, made here so that no file of the repository is needed."""
    kids = " ".join(f"{3 + i} 0 R" for i in range(pages))
    objects = [b"<</Type/Catalog/Pages 2 0 R>>", f"<</Type/Pages/Count {pages}/Kids[{kids}]>>".encode()]
    objects += [b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 300]>>"] * pages
    out = bytearray(b"%PDF-1.7\n")
    offsets = []
    for number, body in enumerate(objects, 1):
        offsets.append(len(out))
        out += b"%d 0 obj\n" % number + body + b"\nendobj\n"
    table = len(out)
    out += b"xref\n0 %d\n0000000000 65535 f \n" % (len(objects) + 1)
    out += b"".join(b"%010d 00000 n \n" % offset for offset in offsets)
    out += b"trailer\n<</Size %d/Root 1 0 R>>\nstartxref\n%d\n%%%%EOF\n" % (len(objects) + 1, table)
    return bytes(out)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("folder", type=Path)
    parser.add_argument("--image")
    options = parser.parse_args()
    program_folder = options.folder.resolve()
    windows = os.name == "nt"

    with tempfile.TemporaryDirectory() as place:
        work = Path(place)
        (work / "my file.pdf").write_bytes(pdf(3))
        (work / "two.pdf").write_bytes(pdf(1))
        (work / "broken.pdf").write_bytes(b"not a document")
        (work / "out").mkdir()
        if options.image:
            command = ["docker", "run", "--rm", "-i", "--network", "none", "--user", f"{os.getuid()}:{os.getgid()}",
                       "-v", f"{program_folder}:/program:ro", "-v", f"{work}:/work", "-w", "/work",
                       options.image, "/program/pdfapp"]
        else:
            command = [str(program_folder / ("pdfapp.exe" if windows else "pdfapp"))]

        def run(*arguments, code=0, text=""):
            done = subprocess.run(command + ["--lang", "en", *arguments], cwd=work, input=text.encode(),
                                  capture_output=True, timeout=300)
            out, err = done.stdout.decode(), done.stderr.decode()
            print(f"$ {' '.join(arguments)} -> {done.returncode}")
            assert done.returncode == code, f"expected {code}\n{out}{err}"
            return out, err

        def made(name):
            assert (work / name).is_file(), f"{name} is missing: {sorted(os.listdir(work))}"

        out, _ = run("--help")
        assert "merge" in out
        _, err = run("rotate", "my file.pdf")
        assert err == "", err  # Nothing but the results when nobody is looking.
        made("my file-rotated.pdf")
        # Drawing pages needs PDFium.
        run("pdf-to-images", "my file.pdf")
        made("my file-page-3.jpg")
        run("merge", "--output", "out", "my file.pdf", "two.pdf")
        assert len(os.listdir(work / "out")) == 1, os.listdir(work / "out")
        out, _ = run("compress", "--json", "my file.pdf")
        assert json.loads(out)["files"][0]["error"] is None, out
        out, _ = run("rotate", "--json", "broken.pdf", code=1)
        assert json.loads(out)["files"][0]["error"]["code"], out
        run("rotate", "--angle", "45", "two.pdf", code=2)
        run("mrge", "two.pdf", code=2)
        run("protect", "--new-password-stdin", "two.pdf", text="a secret\n")
        made("two-protected.pdf")
        run("rotate", "two-protected.pdf", code=1)
        run("rotate", "--password-stdin", "two-protected.pdf", text="a secret\n")
        made("two-protected-rotated.pdf")
        # Writing needs the fonts: inside the worker, or in a folder beside it.
        text = {"text": {"text": "Approved", "bold": True}}
        box = {"center": {"x": 100, "y": 100}, "size": {"width": 100, "height": 30}}
        added = {"version": 1, "objects": [{"page": 1, "placement": box, "content": text}]}
        (work / "added.json").write_text(json.dumps(added))
        run("edit", "--edits", "added.json", "two.pdf")
        assert b"LiberationSans-Bold" in (work / "two-edited.pdf").read_bytes()
        if (program_folder / "fonts").is_dir() and not options.image:
            # A program without its fonts says so, and writes with no other one.
            broken = work / "without fonts"
            shutil.copytree(program_folder, broken, symlinks=True)
            font = broken / "fonts/LiberationSans-Bold.ttf"
            for damage in (lambda: font.write_bytes(font.read_bytes()[:-1] + b"?"), font.unlink):
                damage()
                (work / "two-edited.pdf").unlink(missing_ok=True)
                whole, command = command, [str(broken / Path(command[0]).name)]
                out, _ = run("edit", "--json", "--edits", "added.json", "two.pdf", code=1)
                command = whole
                assert json.loads(out)["files"][0]["error"]["code"] == "fonts-unavailable", out
                assert not (work / "two-edited.pdf").exists()
        (work / "-draft.pdf").write_bytes(pdf(1))
        run("rotate", "--", "-draft.pdf")
        made("-draft-rotated.pdf")
        out, _ = run("rotate", "--json", "--angle", "45", "two.pdf", code=2)
        assert json.loads(out)["error"]["code"] == "usage", out
        # A name that starts with a hyphen, without `--`, is never taken for a request for help.
        (work / "-hello.pdf").write_bytes(pdf(1))
        run("rotate", "-hello.pdf", code=2)
        os.remove(work / "-hello.pdf")
        if windows:
            # The shell does not expand patterns there: the program does.
            run("repair", "--output", "out", "m*.pdf")
            assert len(os.listdir(work / "out")) == 3, os.listdir(work / "out")
        if not windows and not options.image:
            link = work / "a link"
            link.symlink_to(program_folder / "pdfapp")
            command = [str(link)]
            run("pdf-to-images", "two.pdf")
            made("two-page-1.jpg")
    print("All done.")


if __name__ == "__main__":
    sys.exit(main())
