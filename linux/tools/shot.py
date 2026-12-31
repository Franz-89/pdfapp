"""Opens the app as asked and takes a picture of its window."""

import argparse
import tempfile
from pathlib import Path

from uitest import App, make


def main():
    parser = argparse.ArgumentParser(prog="ui.sh shot")
    parser.add_argument("--size", help="of the window, WIDTHxHEIGHT before scaling")
    parser.add_argument("--scale", type=int, default=1)
    parser.add_argument("--scheme", choices=["light", "dark"], default="light")
    parser.add_argument("--lang", choices=["en", "it"], default="en")
    parser.add_argument("--text", type=float, default=1, help="the size of the text")
    parser.add_argument("--contrast", action="store_true")
    parser.add_argument("--name", help="of the picture")
    parser.add_argument("--tool", help="chosen by its name")
    parser.add_argument("files", nargs="*", help="KIND:NAME:PAGES, see examples/papers.rs")
    args = parser.parse_args()
    name = args.name or f"{args.lang}-{args.scheme}-{args.scale}x"
    folder = Path(tempfile.mkdtemp())
    files = []
    for file in args.files:
        kind, path, pages = file.split(":")
        files.append(make(kind, folder / path, pages))
    app = App(
        name,
        files,
        lang=args.lang,
        scheme=args.scheme,
        scale=args.scale,
        text_scale=args.text,
        contrast=args.contrast,
    )
    try:
        if args.files:
            app.settle()
        if args.tool == "edit":
            app.edit()
        elif args.tool:
            app.choose(args.tool)
        if args.size:
            width, height = (int(side) * args.scale for side in args.size.split("x"))
            app.resize(width, height)
        print(app.screenshot())
        print(app.tree())
        for line in app.complaints():
            print(line)
    finally:
        app.stop()


if __name__ == "__main__":
    main()
