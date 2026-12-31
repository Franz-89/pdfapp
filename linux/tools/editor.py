"""Prints how fast the editor of the pages is: until a page is seen, dragging, zooming, scrolling."""

import subprocess
import sys

from uitest import PAPERS, App, tempfile


def main():
    # The size of the window before scaling, and the scale.
    width, height, scale = [int(typed) for typed in sys.argv[1:]] or [1200, 800, 1]
    with tempfile.TemporaryDirectory() as folder:
        # 100 pages of text, some with a photo.
        subprocess.run([PAPERS, "measure", folder], check=True)
        app = App("editor", [f"{folder}/first.pdf"], extra={"PDFAPP_MEASURE_EDITOR": "1"}, scale=scale)
        try:
            app.resize(width * scale, height * scale)
            app.process.wait(timeout=600)
            print(app.log())
        finally:
            app.stop()


if __name__ == "__main__":
    main()
