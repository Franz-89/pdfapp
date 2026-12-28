"""Opens the app as asked and takes a picture of its window."""

import argparse

from uitest import App


def main():
    parser = argparse.ArgumentParser(prog="ui.sh shot")
    parser.add_argument("--size", help="of the window, WIDTHxHEIGHT before scaling")
    parser.add_argument("--scale", type=int, default=1)
    parser.add_argument("--scheme", choices=["light", "dark"], default="light")
    parser.add_argument("--lang", choices=["en", "it"], default="en")
    parser.add_argument("--name", help="of the picture")
    args = parser.parse_args()
    name = args.name or f"{args.lang}-{args.scheme}-{args.scale}x"
    app = App(name, lang=args.lang, scheme=args.scheme, scale=args.scale)
    try:
        if args.size:
            width, height = (int(side) * args.scale for side in args.size.split("x"))
            app.resize(width, height)
        print(app.screenshot())
        for line in app.complaints():
            print(line)
    finally:
        app.stop()


if __name__ == "__main__":
    main()
