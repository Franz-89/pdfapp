"""Prints how long the frames take while a long document scrolls page by page, and while many of
its pages change."""

import sys

from uitest import App, make, tempfile


def main():
    pages, scale = [int(typed) for typed in sys.argv[1:]] + [5000, 1][len(sys.argv) - 1 :]
    with tempfile.TemporaryDirectory() as folder:
        file = make("lease", f"{folder}/a.pdf", pages)
        app = App("scroll", [file], extra={"PDFAPP_MEASURE_PAGES": "1"}, scale=scale)
        try:
            app.settle()
            app.choose("organize")
            app.process.wait(timeout=120)
            print(app.log())
        finally:
            app.stop()


if __name__ == "__main__":
    main()
