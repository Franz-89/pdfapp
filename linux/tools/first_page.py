"""Prints how long it takes to see the first page of a document, and the memory the app takes."""

import subprocess
import tempfile

from uitest import BINARY, PAPERS, environment


def main():
    with tempfile.TemporaryDirectory() as folder:
        subprocess.run([PAPERS, "measure", folder], check=True)
        env = environment()
        env["PDFAPP_MEASURE_FIRST_PAGE"] = folder
        # As when nobody listens to the window: telling it everything takes time and memory.
        env["GTK_A11Y"] = "none"
        subprocess.run([BINARY], env=env, check=True, timeout=240)


if __name__ == "__main__":
    main()
