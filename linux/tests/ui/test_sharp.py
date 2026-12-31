"""The small pages on a screen with two pixels for each unit of the window."""

import subprocess
import unittest

from uitest import SHOTS, Case


class Sharp(Case):
    def detail(self, renderer):
        """How much is lost in the picture of a page if it has half of the pixels: the mean, of 255."""
        extra = {"GSK_RENDERER": renderer}
        app = self.open(self.make("lease", f"{renderer}.pdf", 1), scale=2, extra=extra)
        app.settle(f"{renderer}.pdf")
        app.screenshot(f"sharp-{renderer}")
        x, y, width, height = app.place(app.cells()[0])
        # The middle of the page, without its edges and what is written below.
        crop = f"{width // 3}x{height // 3}+{x - width // 6}+{y - height // 4}"
        path = SHOTS / f"sharp-{renderer}-page.png"
        subprocess.run(["import", "-window", "root", "-crop", crop, "+repage", str(path)], check=True)
        half = ["(", "+clone", "-filter", "box", "-resize", "50%", "-filter", "triangle", "-resize", "200%", ")"]
        command = ["magick", str(path), "-colorspace", "gray", *half, "-compose", "difference", "-composite"]
        command += ["-format", "%[fx:mean*255]", "info:"]
        found = subprocess.run(command, capture_output=True, text=True, check=True).stdout
        print(f"{renderer}: {crop} detail {found}")
        app.stop()
        return float(found)

    def test_each_pixel_is_used(self):
        """The picture has as many as there are on the screen. Through a filter it was 3.4 and 4.4, and it is 6.2."""
        for renderer in ("cairo", "gl"):
            with self.subTest(renderer):
                self.assertGreater(self.detail(renderer), 5.5)


if __name__ == "__main__":
    unittest.main()
