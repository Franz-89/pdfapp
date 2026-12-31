"""Prints how fast the lines and images of a document are changed: taking, writing, dragging, scrolling."""

import sys

from uitest import App, make, tempfile


def main():
    # A document of `papers.rs` or a file, the size of the window before scaling, and the scale.
    kind, *typed = sys.argv[1:] or ["crowded"]
    width, height, scale = [int(one) for one in typed] or [1200, 800, 1]
    with tempfile.TemporaryDirectory() as folder:
        file = kind if kind.endswith(".pdf") else make(kind, f"{folder}/a.pdf", 3)
        app = App("pieces", [file], extra={"PDFAPP_MEASURE_EDITOR": "pieces"}, scale=scale)
        try:
            app.resize(width * scale, height * scale)
            app.process.wait(timeout=600)
            print(app.log())
        finally:
            app.stop()


if __name__ == "__main__":
    main()
