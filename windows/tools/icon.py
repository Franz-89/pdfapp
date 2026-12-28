#!/usr/bin/env python3
"""Draws the icon of the program and writes it in windows/app.ico, in all the sizes of Windows.

    python3 windows/tools/icon.py

It is the sheet of the empty desk, in the green of the app. Only the standard library is needed.
Run it again after changing the drawing, and commit the result.
"""

import math
import struct
import zlib
from pathlib import Path

SIZES = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256]
GREEN = (0x1F, 0x6F, 0x5C)
LIGHT_GREEN = (0x2F, 0x8B, 0x74)
FOLD = (0xA9, 0xDC, 0xCD)
BELOW = [(0x8F, 0xC9, 0xB9), (0x5F, 0xAE, 0x99)]
WHITE = (0xFF, 0xFF, 0xFF)

# The sheet is 74 wide and 100 tall around the middle, as in the painter.
LEFT, TOP, RIGHT, BOTTOM = -37.0, -50.0, 37.0, 50.0


def in_round(x, y, left, top, right, bottom, radius):
    """Whether a point is in a rectangle with round corners."""
    dx = max(left + radius - x, 0, x - (right - radius))
    dy = max(top + radius - y, 0, y - (bottom - radius))
    inside = left <= x <= right and top <= y <= bottom
    return inside and dx * dx + dy * dy <= radius * radius


def turned(x, y, degrees):
    """The point as a sheet turned by so much sees it."""
    angle = math.radians(-degrees)
    return x * math.cos(angle) - y * math.sin(angle), x * math.sin(angle) + y * math.cos(angle)


class Drawing:
    """How much detail there is at a size."""

    def __init__(self, size):
        self.size = size
        self.is_small = size < 40
        # Alone it can be larger.
        self.unit = size * (0.94 if self.is_small else 0.80) / 100
        self.radius = 9.0 if self.is_small else 6.0
        self.corner = 26.0 if self.is_small else 20.0
        self.bars = self.lines()

    def lines(self):
        """The written lines: left, top, right, bottom, on whole pixels when it is small."""
        if self.size < 24:
            wanted = [(-22, -12, 10, 0), (-22, 14, 22, 26)]
        elif self.is_small:
            wanted = [(-22, -22, 4, -13), (-22, 0, 22, 8), (-22, 20, 14, 28)]
        else:
            wanted = [(-24, -25, 4, -18), (-24, -6, 24, -1), (-24, 7, 24, 12), (-24, 20, 9, 25)]
        if not self.is_small:
            return wanted
        middle = self.size / 2

        def snap(value):
            return (round(value * self.unit + middle) - middle) / self.unit

        return [tuple(snap(value) for value in bar) for bar in wanted]

    def at(self, x, y):
        """The colour at a point, or None outside."""
        cut = (x - (RIGHT - self.corner)) - (y - TOP)
        if in_round(x, y, LEFT, TOP, RIGHT, BOTTOM, self.radius) and cut <= 0:
            for index, (left, top, right, bottom) in enumerate(self.bars):
                radius = 0 if self.is_small else (bottom - top) / 2
                if in_round(x, y, left, top, right, bottom, radius):
                    return WHITE if index == 0 else (0xCF, 0xE6, 0xDF)
            if x > RIGHT - self.corner and y < TOP + self.corner:
                return FOLD
            part = (y - TOP) / (BOTTOM - TOP)
            return tuple(a + (b - a) * part for a, b in zip(LIGHT_GREEN, GREEN))
        if not self.is_small:
            for degrees, color in ((9.0, BELOW[1]), (-11.0, BELOW[0])):
                if in_round(*turned(x, y, degrees), LEFT, TOP, RIGHT, BOTTOM, self.radius):
                    return color
        return None

    def pixels(self):
        """Red, green, blue and opacity of each pixel, from the mean of many points in it."""
        many = 8 if self.size <= 64 else 4
        steps = [(step + 0.5) / many for step in range(many)]
        middle = self.size / 2
        rows = []
        for row in range(self.size):
            line = bytearray()
            for column in range(self.size):
                found = []
                for down in steps:
                    for right in steps:
                        x = (column + right - middle) / self.unit
                        y = (row + down - middle) / self.unit
                        color = self.at(x, y)
                        if color:
                            found.append(color)
                if found:
                    line += bytes(round(sum(part) / len(found)) for part in zip(*found))
                    line.append(round(255 * len(found) / many**2))
                else:
                    line += b"\0\0\0\0"
            rows.append(bytes(line))
        return rows


def png(size, rows):
    def chunk(kind, data):
        whole = kind + data
        return struct.pack(">I", len(data)) + whole + struct.pack(">I", zlib.crc32(whole))

    header = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    data = zlib.compress(b"".join(b"\0" + row for row in rows), 9)
    start = b"\x89PNG\r\n\x1a\n"
    return start + chunk(b"IHDR", header) + chunk(b"IDAT", data) + chunk(b"IEND", b"")


def bitmap(size, rows):
    """As the oldest parts of Windows want the small sizes: from the bottom, blue first."""
    header = struct.pack("<IiiHHIIiiII", 40, size, size * 2, 1, 32, 0, 0, 0, 0, 0, 0)
    data = bytearray()
    for row in reversed(rows):
        for at in range(0, len(row), 4):
            red, green, blue, opacity = row[at : at + 4]
            data += bytes((blue, green, red, opacity))
    mask = bytes((size + 31) // 32 * 4 * size)
    return header + bytes(data) + mask


def main():
    images = []
    for size in SIZES:
        rows = Drawing(size).pixels()
        images.append(png(size, rows) if size >= 128 else bitmap(size, rows))
    start = 6 + 16 * len(images)
    entries = b""
    for size, image in zip(SIZES, images):
        entries += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(image), start)
        start += len(image)
    file = Path(__file__).resolve().parent.parent / "app.ico"
    file.write_bytes(struct.pack("<HHH", 0, 1, len(images)) + entries + b"".join(images))
    print(f"{file.name}: {file.stat().st_size} bytes")


if __name__ == "__main__":
    main()
