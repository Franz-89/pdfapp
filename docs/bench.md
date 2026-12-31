# Speed measures

What the design asks for, how to measure it and what was measured. The targets are for an Apple M4 Pro.
Nothing here is estimated: what was not measured says so.

**Do not compare the columns as if they were one computer.** Only the Mac is a real computer with a graphics
card. The Windows app was measured on the virtual machines that GitHub gives to CI (Windows Server 2025 for
x64, Windows 11 for ARM64), the Linux app on virtual machines too: there everything is drawn by the processor.

## The three apps

2026-12-28; the pages of the Mac app 2026-12-30.

| | Mac app | Windows app | Linux app | Target |
|---|---|---|---|---|
| Machine | Apple M4 Pro, macOS 27.3 | GitHub, x64 and ARM64 | Fedora 45 ARM64, 4 processors, 4 GB, on the M4 Pro | |
| Start to usable window | about 190 ms; the first time after a build 500–780 ms | x64 94–105 ms, ARM64 59–68 ms | 280 ms | under 300 ms |
| First page of a 100 page PDF | 26 ms (engine alone); 99 ms in the window, of 1,000 pages | x64 66–70 ms, ARM64 93–110 ms | x64 65 ms, ARM64 51 ms (GitHub) | under 200 ms |
| Scrolling 1,000 pages, a frame: middle, 99%, longest | 7.0, 11.3, 15.3 ms | x64 2.0, 3.2, 6.6 ms; ARM64 3.5, 4.5, 8.1 ms | 13.3 and 14.0 ms at 1600 × 1000 (longest not noted); middle of 101 ms on a whole 4K screen at 200% | no frame over 33 ms |
| Memory, app and workers | 28 MB empty (app alone), about 236 MB after scrolling 1,000 pages | x64 38 MB empty, 85 MB with 300 PDFs; ARM64 43 and 90 MB | 229 MB empty, 282–328 MB with 300 PDFs | none set |

The Linux times between frames are those of the screen (75 Hz) when nothing is late. There the first start
with nothing in the file cache took 940 ms, and how GTK draws matters: 280 ms with Vulkan in software, 140 with
`GSK_RENDERER=gl`, 80 with `cairo`.

## The page editor

A document of 100 pages of text. Release builds.

| | Mac app | Windows app | Linux app | Target |
|---|---|---|---|---|
| Machine and date | Apple M4 Pro, 2026-12-30 and 31, window of 1,200 × 800, out of sight | GitHub, x64 and ARM64, 2026-12-31 | container on the M4 Pro, X11 without a graphics card, 2026-12-30 and 31, window of 1,200 × 800 | |
| Page seen after choosing Edit | 49 ms, all sharp 124 ms | sharp: x64 33 ms, ARM64 27 ms | 35 ms, sharp 54 ms | under 200 ms |
| Longest frame while something is dragged | 15.1 ms | x64 29.1 ms, ARM64 15.1 ms | 21.8 ms | under 33 ms |
| Longest frame while scrolling | 8.3 ms | x64 5.1 ms, ARM64 6.1 ms | 19.6 ms | under 33 ms |
| Sharp after a change of the zoom | 106 ms | x64 100 ms, ARM64 121 ms | 93–106 ms | under 200 ms |
| A letter in a text of 100,000: middle, longest | 5.9 ms, 99% in 10.4 ms | x64 13, 78 ms; ARM64 14, 52 ms | 20, 47 ms | under 33 ms |
| A movement in a line by hand of 6,000 points: middle, and transparent | 1.1, 1.4 ms | x64 4.4, 4.5 ms; ARM64 4.0, 4.3 ms | 1.9, 2.3 ms | under 33 ms |
| The same with 20,000 points | 1.6, 1.8 ms | x64 7.8, 8.2 ms; ARM64 5.4, 5.8 ms | 1.5, 2.0 ms | under 33 ms |
| An image of 6000 × 5000 pasted, until it is on the page | not measured | x64 0.9–1.6 s, ARM64 1.1–1.3 s | PNG 0.7–0.9 s, JPEG 0.4 s | none set |
| The same, of 12000 × 9000 | not measured | x64 3.6–6.4 s, ARM64 4.3–4.9 s | not measured | none set |

- **Mac:** the figures are the work of the app for a frame, not what the screen shows, and the computer had other
  builds going on. That evening, short of memory, single frames took up to 368 ms: the system had taken the
  memory away and brought it back. In a window of 2,560 × 1,350 the page is seen in 57 ms, the longest frame of a
  drag is 16.1 ms and the zoom is sharp after 140 ms. What was already in the document, on 2026-12-31, on four documents,
  one of them with 2,000 lines on a page: from the click to the caret in a line at most 34 ms, a letter at most 15 ms, a
  movement of a line or an image at most 5.1 ms. The page has the change 8 to 17 ms after the end, once 158 ms.
- **Windows:** one run each, and more for the images; the longest frame of a drag was 13.7 to 29.1 ms in the runs of
  those days. In a text of about 100,000 letters without paragraphs, a letter that makes the lines wrap again does
  **not** meet the target: on x64 4 of 20 took more than 33 ms, the longest 78 ms, and 93 in the round before. The
  window answers while an image is pasted, and after 0.7 seconds it shows that something is coming.
- **Linux:** much the same with GL done by the processor. In a long text single letters are over the target: the
  longest took 35 to 47 ms in each of six runs. Of 1,600 movements in long lines none is. In a window of 1600 × 1000
  two frames in all the runs were over it: 34.0 ms while dragging (GL) and 90.9 ms while scrolling (cairo). On a
  whole screen of 3840 × 2160 at 200% the zoom does **not** meet its target: sharp after 330 to 410 ms (260 to 295
  with GL). It answers at once, with the picture of before made larger.
- The start of the three apps did not change with the editor.

The lines and images that are already in a document, on Linux, in the same container on 2026-12-31. The first page has
2,000 lines, all told to a screen reader; a real one of 30 lines gives the same.

| | Cairo | GL by the processor | Target |
|---|---|---|---|
| From the click on a line to its caret: middle, longest | 18, 19 ms | 15, 38 ms | under 100 ms |
| A letter | 6, 15 ms | 7, 17 ms | under 33 ms |
| From the release of a line to the page with it | 36, 42 ms | 37, 38 ms | under 200 ms |
| Longest frame while a line is dragged | 19.7 ms | 27.7 ms | under 33 ms |
| Longest frame while scrolling and zooming | 18.9 ms | 21.7 ms | under 33 ms |

At 200% one frame of 240 took 38 ms with cairo while scrolling. With GL by the processor zooming there does **not** meet
the target: 24 frames of 60, up to 80 ms.

The same in the other two apps, 2026-12-31, longest times unless said otherwise:

| | Mac app, M4 Pro, out of sight | Windows app, GitHub x64; ARM64 | Target |
|---|---|---|---|
| From the click on a line to its caret | 34 ms | middle 28, longest 43 ms; 32, 42 ms | under 100 ms |
| A letter | 15 ms of work | middle 1.0, longest 9.4 ms; 1.3, 9.7 ms | under 33 ms |
| From the end of a change to the page with it | 8 to 17 ms, once 158 ms | middle 28, longest 61 ms; 24, 37 ms | under 200 ms |
| A movement of what is dragged | 5.1 ms of work | middle 0.5, longest 2.8 ms; 0.8, 3.2 ms | under 33 ms |

The Mac figures are from four documents, one with 2,000 lines on a page, with other programs working: they are the
work of the app, not what a screen shows. The Windows page has 1,740 lines, and its figures are of an earlier commit
of the change that added them.

The engine alone, with a real worker in an optimized build on a Mac, on 159 pages, 2026-12-31:

| Question | Median | 95% | Longest | Target |
|---|---|---|---|---|
| Pieces of a page, the first time | 0.8 ms | 5 ms | 17 ms | 100 ms |
| Letters of a line | 0.6 ms | 3 ms | 5 ms | 100 ms |
| A piece alone | 2 ms | 12 ms | 36 ms | |
| What will surprise | 1.2 ms | 4 ms | 5 ms | |
| First tile after a new change | 3 ms | 14 ms | 65 ms | 100 ms |
| Last of the six tiles of the page | 9 ms | 36 ms | 73 ms | 200 ms |
| Small picture | 3 ms | 16 ms | 31 ms | |

The table is from before a changed line was judged by its drawing. With that, without a worker, on 182 changes of
118 files: the first tile takes 2.8 ms in the median, 15 ms in 95% and 44 ms at worst. A page that is one color scan
at 600 dots per inch takes 263 ms for the first tile after a new change, over the target: PDFium reads the whole
image again.

### The work behind it

What is the same in the three apps, without painting and without the engine: the event, the new frame, and what
changed since the last. 2026-12-30 and 31, Apple M4 Pro, with other builds going on, 200 times each.
`cargo run --release -p pdfapp-desk --example editor_speed`: 1,000 pages, 500 objects on the page in sight, a
window of 1,500 × 900 at 200%.

| Event | Median | Longest |
|---|---|---|
| One of the 500 objects is dragged | 0.03 ms | 0.12 ms |
| All the 500 are dragged together | 0.21 ms | 0.32 ms |
| A letter in a text | 0.04 ms | 0.09 ms |
| A letter in a text of 100,000 letters | 4.8 ms | 13.8 ms |
| The list of the 500 objects for a screen reader | 0.11 ms | 0.15 ms |
| Undo | 0.09 ms | 0.10 ms |
| A step of the zoom | 0.03 ms | 0.08 ms |

The pictures of the pages kept take at most 255 MB.

`cargo run --release -p pdfapp-desk --example stroke_speed`: a line drawn by hand, all over a page; median of the
last 100 movements.

| Points in the line | 100 | 1,000 | 6,000 | 50,000 |
|---|---|---|---|---|
| A movement, opaque line | 0.01 ms | 0.01 ms | 0.01 ms | 0.01 ms |
| A movement, transparent line | 0.01 ms | 0.02 ms | 0.08 ms | 0.38 ms |
| The pen goes up | 0.22 ms | 0.31 ms | 1.6 ms | 3.8 ms |

`cargo run --release -p pdfapp-page --example speed`, the objects alone: 2,000 characters are laid out in
0.07 ms, 500 objects of every kind drawn in 1.5 ms, and the first text, which reads the font, takes 0.4 ms at
most. A key in a line of 120 letters of the original page takes 0.03 ms, drawing included (2026-12-31, with other
builds going on).

### The fonts

They add 4.4 MB to a program that writes text, and the code around them 1.3 MB: 3.0 MB compressed. The packages
for the Mac have them once in a folder, for all the programs and both processors: the disk image went from 32.3 to
25.5 MB and the command line archive from 19.1 to 16.7 MB. There the app reads and checks them when the editor
opens for the first time, in 6 ms. The installer for Windows would gain nothing, and the Flatpak 1.5 MB.

## The engine

2026-12-28, Apple M4 Pro (14 cores, 24 GB), macOS 27.3, `cargo xtask bench --runs 9`, with other builds going on; the
last four rows 2026-12-30. The engine was not measured on Windows, Linux or an Intel Mac, nor with the documents on
a cold disk.

| Action | Median | Range | Target |
|---|---|---|---|
| First page of a 100 page PDF, with worker start | 26 ms | 26–208 ms, one run of 18 over | under 200 ms |
| Merge 10 PDFs, 109 MB in total | 50 ms and 41 ms | 35–136 ms | under 1 s |
| Compress 100 scanned pages at 300 dpi | 639 ms and 644 ms | 628–650 ms | under 5 s |
| Write 20 objects on each of 100 pages | 127 ms | 124–134 ms | under 1 s |
| Area of 2,000 × 1,400 pixels at 800%, with worker start, 100 pages | 41 ms | 41–42 ms | under 200 ms |
| The same in a document of 1,000 pages | 48 ms | 46–96 ms | under 200 ms |
| Another area of the same page | 18 ms | 18 ms | under 200 ms |

While whole pages are looked through at 200%, three at a time, the workers take 450 to 640 MB, and nothing 15
seconds after the last request.

### Images shown and saved

An image of 6000 × 5000 pixels, 2026-12-31, the same Mac:
`cargo run --release -p pdfapp-engine --example picture_speed <images>`. "Hurried" is a PNG as an app writes it while a
person waits. With 4 threads the photos take 0.8 s to go in a document.

| PNG | MB | Shown, 1024 pixels | In a document | MB there |
|---|---|---|---|---|
| photo, hurried | 34.0 | 168 ms | 469 ms | 30.7 |
| photo, well compressed | 29.1 | 176 ms | 145 ms | 29.1 |
| photo with transparency, hurried | 41.5 | 222 ms | 497 ms | 31.0 |
| photo with transparency, not compressed | 120.0 | 110 ms | 389 ms | 31.0 |
| text, hurried | 8.6 | 94 ms | 77 ms | 1.8 |

What is saved has zlib at level 5, with the best of the five PNG filters for each row. What is only looked at has level
2. On the photo with transparency (120 MB unpacked), in blocks of 1 MB on all the processors:

| Level | "Up" only | The best filter |
|---|---|---|
| 2 | 35.0 MB, 0.07 s | 33.0 MB, 0.07 s |
| 3 | 33.3 MB, 0.15 s | 31.3 MB, 0.14 s |
| 5 | 32.9 MB, 0.24 s | **31.0 MB, 0.24 s** |
| 6 | 31.9 MB, 0.68 s | 30.0 MB, 0.68 s |
| 8 | 31.2 MB, 1.54 s | 29.2 MB, 1.74 s |

### Compression levels

2026-12-28, same computer, with a load average of about 9 from other programs: `cargo xtask bench
--runs 7`, then three runs of the command line in release on the same 100 scans (109 MB) for each
level; the median time and peak are shown. The worker's memory was sampled every 20 ms.

| Level | JPEG encoder | Size of the result | Time | Peak memory |
|---|---|---|---|---|
| Light | `jpeg-encoder` | 92.6 MB | 1.2 s | 1.0 GB |
| Recommended | `jpeg-encoder` | 40.6 MB | 0.8 s | 650 MB |
| Strong | `mozjpeg-rs` | 16.5 MB | 1.2 s | 580 MB |

With `jpeg-encoder`, Strong gave 19.0 MB in 0.5 s. `mozjpeg-rs` for the other two levels was
measured and left out, because speed comes first: at settings that look the same, Light would
give 78.5 MB in 4.6 s and Recommended 34.5 MB in 2.1 s, and pages would be slower to draw (with
PDFium, 12.5 ms instead of 7.8 for a Recommended result).

## Measuring

### The engine

```sh
cargo xtask fetch-pdfium                       # once
cargo xtask bench                              # 5 runs of each measure, the median counts
cargo xtask bench --runs 9 --save base.json    # keep the medians
cargo xtask bench --baseline base.json         # later: fail when one is over 20% slower
```

It builds itself and the worker in release, and makes its documents in `target/bench/v1/` the first time (about
120 MB): 100 and 1,000 pages of text, one in five with a photo; 100 A4 color scans at 300 dpi; the same scans in 10
files. A baseline is only comparable on the same computer, so none is kept in the repository. Close other heavy
programs first.

- **First page** and **area:** from starting the engine, so a new worker process, to having the pixels: page 1 drawn
  1600 pixels high, or what an editor zoomed in at 800% asks for.
- **Merge**, **compress** (the recommended level) and **write 20 objects** (texts, shapes, transparent ones,
  highlights): from submitting the job to a new engine until it finishes, with the result on disk.

### The apps

Each app measures itself, in a release build, when one of these variables is set. It prints on the standard error or
output; on Windows the same name with `_FILE` at the end names a file to write in.

| Variable | What it measures |
|---|---|
| `PDFAPP_MEASURE_LAUNCH=1` | From the start to the first window that answers; then it quits |
| `PDFAPP_MEASURE_PAGES` | How long the frames take while the pages of a long document scroll. On the Mac it is the path of the document, elsewhere `1` |
| `PDFAPP_MEASURE_FIRST_PAGE` | Windows and Linux: until the first page of a document given to the window is seen, five times, and the memory with 0, 1 and 300 files. On Windows it is a folder with `first.pdf`, which the test `a_thousand_pages_to_measure` leaves in `target/tmp/measure` |
| `PDFAPP_MEASURE_EDITOR` | The table of the page editor. On the Mac it is the path of the document, elsewhere `1`. On Linux `pieces` measures the lines and images of the document |
| `PDFAPP_MEASURE_PIECES=1` | Windows: from a click on a line of the document to the caret, a letter in it, dragging it, and until the page has it. The test `a_thousand_pages_to_measure` leaves `target/tmp/crowded.pdf`, with two thousand lines |

- **Mac:** add `PDFAPP_SEEN=1` for the start and for figures of what the screen shows, when nobody is using the
  computer: see the rule in [CONTRIBUTING.md](../CONTRIBUTING.md#rules). `PDFAPP_MEASURE_IMAGE=photo.jpg` drags that
  too, and `PDFAPP_MEASURE_LINES=1` measures only long lines, long texts and the paper of the signature.
  `PDFAPP_MEASURE_PIECES=1` measures only the lines and the first image that are in the document.
- **Linux:** `linux/tools/container.sh check.sh release` prints the start, the first page and the memory;
  `check.sh release scroll` the scrolling; `ui.sh editor WIDTH HEIGHT SCALE`, with the app built in release, the editor, and `ui.sh pieces FILE` the lines and images of a document.
- **Windows:** CI does it after every release build.
