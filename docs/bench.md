# Speed measures

The design sets speed targets on an Apple M4 Pro. This page says how to measure them and what was
measured. Nothing here is estimated: a target that cannot be measured yet says so.

## The three apps side by side

Taken on 2026-12-28, those of the pages of the Mac app on 2026-12-30, on very different machines: **do not compare the columns as if they were one
computer**. Only the Mac is a real computer with a graphics card. The details are further down.

| | Mac app | Windows app | Linux app | Target |
|---|---|---|---|---|
| Machine | Apple M4 Pro, macOS 27.3 | GitHub's **virtual** machines, **no graphics card**: x64 (Windows Server 2025) and ARM64 (Windows 11) | **Virtual machine, no graphics card**: Fedora 45 ARM64, 4 processors, 4 GB, on the M4 Pro | |
| Start to usable window | about 190 ms | x64 94–105 ms, ARM64 59–68 ms | 280 ms | under 300 ms |
| First page of a 100 page PDF | 26 ms (engine alone, no window); 99 ms in the window, of 1,000 pages | x64 66–70 ms, ARM64 93–110 ms | x64 65 ms, ARM64 51 ms (GitHub's machines) | under 200 ms |
| Scrolling 1,000 pages, time of a frame | 7.0 ms middle, 11.3 ms 99%, longest 15.3 ms | x64 2.0 ms middle, 3.2 ms 99%, longest 6.6 ms; ARM64 3.5, 4.5, 8.1 ms | 13.3 ms middle, 14.0 ms 99% at 1600 × 1000; 101 ms middle on a 4K screen at 200%, whole screen | no frame over 33 ms |
| Memory, app and workers | 28 MB empty (app alone), about 236 MB after scrolling 1,000 pages | x64 38 MB empty, 85 MB with 300 PDFs; ARM64 43 and 90 MB | 229 MB empty, 282–328 MB with 300 PDFs | none set |

The Linux time between frames is that of the screen (75 Hz) when nothing is late; the Windows
figures are those of the app's own measure, `PDFAPP_MEASURE_PAGES=1`.

## Running them

```sh
cargo xtask fetch-pdfium                       # once
cargo xtask bench                              # 5 runs of each measure, the median counts
cargo xtask bench --runs 9 --save base.json    # keep the medians
cargo xtask bench --baseline base.json         # later: fail when one is over 20% slower
```

The command builds itself and the worker in release, then makes its documents in
`target/bench/v1/` the first time (about 120 MB, the same on every run):

- 100 pages of text, one in five with a photo;
- the same kind of text, 1,000 pages of it;
- 100 A4 pages of colour scans at 300 dpi, about 1.1 MB each;
- the same scans split into 10 files of 10 pages.

A baseline is only comparable on the same computer, so none is kept in the repository. Close
other heavy programs first.

## What each measure times

- **First page:** from starting the engine (so from starting a new worker process) to having the
  pixels of page 1, drawn 1600 pixels high, of the 100 page text document.
- **Area at 800%:** from starting the engine to having 2,000 × 1,400 pixels of page 1 at 800%, as
  an editor zoomed in asks for them; of the 100 page document and of the 1,000 page one. **Another
  area** is the screen to the right of it, asked next of the same engine.
- **Merge** and **compress:** from submitting the job to a new engine until it finishes, which
  includes starting the workers and writing the result on disk. Compress uses the recommended
  level. Merge copies the pages as they are, without recompressing.
- **Write 20 objects on each page:** the tool `edit` on the 100 page text document, 2,000 objects in
  all: texts, shapes, transparent ones and highlights. From submitting the job, as above. Then the
  result is opened again to find them all, which is 48 of the 127 ms.
- **Start to usable window:** measured by each app itself, not by `cargo xtask bench`: started
  with `PDFAPP_MEASURE_LAUNCH=1`, it prints the milliseconds and quits. The Mac app also needs
  `PDFAPP_SEEN=1`, or its window stays out of sight.

The file cache of the system is warm: the documents are not read from a cold disk.

## Results

### The engine and the Mac app

2026-12-28, Apple M4 Pro (14 cores, 24 GB), macOS 27.3, two series of
`cargo xtask bench --runs 9`, one after the other. The computer was also busy with other builds
and a virtual machine (load average 3.6 to 7.4).

| Action | Median | Range | Target | |
|---|---|---|---|---|
| First page of a 100 page PDF, with worker start | 26 ms and 26 ms | 26–208 ms | under 200 ms | met; one run of 18 over |
| Merge 10 PDFs, 109 MB in total | 50 ms and 41 ms | 35–136 ms | under 1 s | met |
| Compress 100 scanned pages at 300 dpi | 639 ms and 644 ms | 628–650 ms | under 5 s | met |
| Start to usable window of the Mac app | about 190 ms | | under 300 ms | met, except the first launch |

Added on 2026-12-30, with the same command and other builds going on (load average about 13):

| Action | Median | Range | Target | |
|---|---|---|---|---|
| Write 20 objects on each of 100 pages of text, a photo on one in five | 127 ms | 124–134 ms | under 1 s | met |

The Mac app opens in about 190 ms (median of 20 launches). The first launch after a build takes
500 to 780 ms and misses the target.

#### The pages in the window

2026-12-30, the same Mac, load average 3 to 5: median of 5 runs, taken in turn with those of the app as it was
before it used `pdfapp-desk`. `PDFAPP_MEASURE_PAGES=file.pdf` puts the file in a window of 1200 × 800 points with
"organize", waits for the first page, and scrolls to the end a quarter of the window at every frame. The document
has 1,000 pages of text with a coloured rectangle.

| Measure | With its own Swift logic | On `pdfapp-desk` |
|---|---|---|
| Start to usable window (20 launches) | 170 ms | 169 ms |
| From adding the file to its first page on screen | 93 ms (93–96) | 99 ms (96–100) |
| Work of the app for a frame: middle | 7.4 ms | 7.0 ms |
| 99% | 11.0 ms | 11.3 ms |
| the longest of 222, in the median run | 16.4 ms | 13.4 ms |
| Memory of the app with an empty window | 35 MB | 28 MB |
| Memory of the app after scrolling | 271 MB (258–345) | 206 MB (204–240) |
| Workers left running, each 9 to 12 MB | 4 | 3 |

The first page comes some milliseconds later, less than a frame of the screen. The likely reason, not measured by
itself: looking whether a file is a folder, which can wait for a disk, is now done away from the main thread.

#### The editor of the pages

2026-12-30, the same Mac, load average 6 to 7. `PDFAPP_MEASURE_EDITOR=file.pdf` opens a file already read in the
editor, drags over its first page a rectangle of 400 × 400 points, filled and half transparent, for 240 frames, then
scrolls for 240 and zooms with two fingers for 120. With `PDFAPP_MEASURE_IMAGE=photo.jpg` it drags that too; then it writes
240 letters. The line of the letters is of one run, that of the photo of one in the small window and of three in the large one. The file has 100 pages of text. **The window was out of sight**, as
in the tests: the figures are the work of the app for a frame, from the event to the end of its transaction, and not
what the screen shows. Median of 5 runs in a window of 1,200 × 800 points and of 3 in one of 2,560 × 1,350, at two
pixels for a point.

| Measure | 1,200 × 800 | 2,560 × 1,350 | Target |
|---|---|---|---|
| Page visible after choosing the tool | 49 ms (47–68) | 57 ms (52–58) | under 200 ms |
| All of it sharp | 124 ms | 225 ms | |
| A frame while the object is dragged: middle, 99% | 1.8 ms, 3.0 ms | 5.5 ms, 10.1 ms | |
| the longest in all the runs | 15.1 ms | 16.1 ms | under 33 ms |
| A photo of 24 million pixels is dragged: middle, 99%, longest | 2.6, 7.0, 7.4 ms | 5.6, 7.3, 8.5 ms | under 33 ms |
| A letter is written: middle, 99%, longest | 3.6, 5.0, 15.8 ms | 4.2, 9.6, 26.5 ms | under 33 ms |
| Eight movements of the pen, in a line of up to 1,920 points: middle, 99% (evening series) | 5.1, 9.9 ms | 4.6, 38.8 ms | |
| A frame while scrolling: middle, 99%, longest | 0.6, 2.7, 8.3 ms | 0.8, 4.8, 22.4 ms | under 33 ms |
| A frame while zooming: middle, 99%, longest | 1.3, 2.8, 6.7 ms | 1.8, 4.1, 7.1 ms | under 33 ms |
| Sharp after a change of the zoom | 106 ms (95–116) | 140 ms (137–141) | under 200 ms |
| A frame through the bridge to Swift | 0.03 ms | 0.10 ms | |

**The longest frames have to be measured again on a quiet computer.** In the evening of the same day, with other builds,
a virtual machine and little free memory, two series of 8 runs had the same middle figures and much longer single frames,
over the target in every kind of movement: up to 103 ms at 1,200 × 800 and 368 ms at 2,560 × 1,350, and once the page took
654 ms to be visible. In those frames the system had taken memory away and brought it back (100 to 350 pages read again
from the disk) or had given the processor to others hundreds of times. In one frame of the series above the same happened:
43 ms while scrolling.

**Long lines, long texts, and the paper of the signature.** 2026-12-31, the same Mac, 1,200 × 800, out of sight, with
`PDFAPP_MEASURE_LINES=1`: one movement or one letter more, up to the painted window, middle and 99% of 120. The line goes
over the same part of the page again and again. One run before and one after, not in turn. For the letters
and the paper the run after was in a slower moment, see below.

| | Before | After |
|---|---|---|
| A solid line of 100, 6,000, 20,000 points | 0.6, 4.0, 36.3 ms (99%: 2.1, 6.4, 39.0) | 0.5, 1.1, 1.6 ms (0.6, 2.0, 3.1) |
| A half transparent one | 1.4, 8.5, 44.7 ms (1.6, 10.2, 47.8) | 0.6, 1.4, 1.8 ms (0.9, 2.5, 3.9) |
| A letter in the middle of a text of 100, 10,000, 99,000 | 2.8, 15.4, 37.2 ms (5.0, 25.8, 143.1) | 3.5, 3.0, 5.9 ms (8.3, 4.4, 10.4) |
| On the paper of the signature, 100, 6,000, 15,000 points | 0.5, 13.4, 89.1 ms (1.1, 15.5, 93.6) | 1.1, 2.7, 4.1 ms (3.9, 7.2, 9.9) |

Later in the same night the computer was two to three times slower, with less load: the build that had given 1.6 ms for
the line of 20,000 points gave 5.1, and the final one, right after it, 5.1 too. The figures of the last two rows, after,
are of that moment, and so the small sizes look slower than before.

In the tests: 3,000 files are read, worked on and shown in 1.1 s, and the longest turn of the main thread is 64 ms of work;
a step of the scroll of 5,000 pages is 2.1 ms, and moving two of them 18 ms.

The start of the app is the same: 175 ms with the editor and 173 ms without, 25 launches of each in turn, out of sight.

The engine was not measured on Windows, Linux or an Intel Mac, nor with the documents on a cold
disk. For Windows and Linux there are only the measures of their apps below, on virtual machines.

### Areas of a page

2026-12-30, same computer, `cargo xtask bench --runs 9` (load average 6 to 10).

| Action | Median | Range | Target | |
|---|---|---|---|---|
| Area of 2,000 × 1,400 pixels at 800%, with worker start, 100 pages | 41 ms | 41–42 ms | under 200 ms | met |
| The same in a document of 1,000 pages | 48 ms | 46–96 ms | under 200 ms | met |
| Another area of the same page | 18 ms | 18 ms | under 200 ms | met |

The same day, with a temporary tool that is not in the repository, on made documents of scans
(one JPEG for each A4 page), load average about 8:

| Action | Median |
|---|---|
| 600 dpi scan, 5 MB: 1,190 × 1,400 pixels at 200%, with worker start | 86 ms |
| The same, 17 MB JPEG | 106 ms |
| 600 dpi scan, 5 MB: the whole page, 4,000 pixels high | 227 ms |
| Scroll step of 4 px with 1, 2 or 3 pages on the screen: text, 300 and 600 dpi scans | 0.7–1.6 ms |

Memory of the workers, their footprints added up, while looking through whole pages at 200%, three
in view, three requests at a time (same tool, same day):

| Documents | Highest | 15 s after the last request |
|---|---|---|
| Text, 300 pages | 452 MB | 0 |
| Scans at 300 dpi, 150 pages | 507 MB | 0 |
| Scans at 600 dpi, 60 pages | 465 MB | 0 |
| Two documents of 1,000 scans | 642 MB | 0 |

Windows and Linux were not measured.

### The Windows app

2026-12-28, on the virtual machines that GitHub gives to CI, **without a graphics card**: Windows
Server 2025 for x64 and Windows 11 for ARM64. They are not all equally fast, so the numbers say
little about a real computer. Release builds.

| Measure | x64 | ARM64 |
|---|---|---|
| Start to the first drawing | 94–105 ms | 59–68 ms |
| Scrolling 1,000 pages in 30 s: a frame, middle | 2.0 ms | 3.5 ms |
| 99% of the frames within | 3.2 ms | 4.5 ms |
| Longest frame | 6.6 ms | 8.1 ms |
| Frames over 33 ms | 0 of 14,551 | 0 of 8,562 |

In other runs of the same code the middle frame took 2.7 to 4.1 ms on x64 and 3.6 to 5.3 ms on
ARM64, and the longest one 22.7 ms. Selecting or turning all of the thousand pages took 3 to 7 ms.

The first page is timed from when the file is given to a window that is open and idle until its page 1
has been painted (`PDFAPP_MEASURE_FIRST_PAGE`, see [CONTRIBUTING.md](../CONTRIBUTING.md)). It starts a
worker the first time. Two runs each; the documents were already in the file cache.

| Measure | x64 | ARM64 |
|---|---|---|
| First page of a 100 page PDF, the first time | 70 and 66 ms | 110 and 93 ms |
| The four times after | 28–68 ms | 84–86 ms |
| Memory with an empty desk | 38 MB | 43 MB |
| With one PDF of 100 pages: app + workers | 41 + 11 MB | 45 + 13 MB |
| With 300 PDFs of 2 pages: app + workers | 52 + 33 MB | 56 + 34 MB |

#### A document being edited

2026-12-30, on the same kind of machines, with the measure of the app itself (`PDFAPP_MEASURE_EDITOR`, see
[CONTRIBUTING.md](../CONTRIBUTING.md)): a document of 100 pages in the window as it opens, 20 ellipses on
the page, one of which is dragged in circles for 5 seconds; then the page is made larger and smaller 6
times, and the document scrolls for 5 seconds. One run each.

| Measure | x64 | ARM64 | Target |
|---|---|---|---|
| From choosing the tool to seeing the page, sharp | 48 ms | 46 ms | under 200 ms |
| Dragging: from a frame to the next, middle | 1.3 ms | 1.3 ms | |
| 99% within | 4.9 ms | 5.6 ms | |
| Longest | 23.0 ms | 13.7 ms | no frame over 33 ms |
| Scrolling: from a frame to the next, middle | 2.2 ms | 2.6 ms | |
| 99% within | 3.9 ms | 3.6 ms | |
| Longest | 5.9 ms | 6.0 ms | no frame over 33 ms |
| Made larger, until it answers, longest of 6 | 6.7 ms | 7.9 ms | |
| Until it is sharp, longest of 6 | 143 ms | 142 ms | under 200 ms |

Of the 6 times only the first draws new pictures: for the others they are still there, and it takes 5 ms.
In that run the app started in 77 to 87 ms on x64 and 89 to 103 ms on ARM64. Before the editor the same
kind of machines took 80 to 95 ms and 56 to 104 ms, so it does not start later.

Long things, 2026-12-31, with the same measure: the middle of 20 times, from the movement or the letter until
it is drawn. One run each.

| Measure | x64 | ARM64 |
|---|---|---|
| A movement in a line of 100 points | 0.7 ms | 0.7 ms |
| 6,000 points | 4.4 ms | 4.0 ms |
| 20,000 points | 7.8 ms | 5.4 ms |
| 20,000 points, at 40% opacity | 8.2 ms | 5.8 ms |
| A letter at the start of a text of 99,000 letters | 17.7 ms | 14.3 ms |
| The slowest of those | 93.4 ms | 52.3 ms |

That text is one paragraph: when a word goes to the next line, all the lines after it are new.

A pasted image that has to be turned into a file first, as the oldest programs give it, takes longer.
2026-12-31, on the same kind of machines, for something like a photo, from the pixels until the image is on
the page. The shortest and the longest of three runs.

| Image | x64 | ARM64 |
|---|---|---|
| 6,000 x 5,000, 30 million pixels | 1.2–1.6 s | 1.1–1.3 s |
| 12,000 x 9,000, 108 million pixels | 5.1–6.4 s | 4.3–4.9 s |

The window answers meanwhile, and after 0.7 seconds it shows that something is coming.

### The Linux app

2026-12-28, in a **virtual machine without a graphics card**: Fedora 45 for ARM64 with GNOME 51 on
Wayland, GTK 4.24, 4 processors and 4 GB of memory, under QEMU on the Apple M4 Pro above, which was
busy with other work (load average about 14). Everything is drawn by the processor. The numbers say
that nothing is slow in the app itself; they do not say how it does on a real computer.

The app was the one of the Flatpak, with the programs built in release from the same code.

| Measure | Result |
|---|---|
| Start to first frame, GTK choosing how to draw (Vulkan, in software) | 280 ms (median of 10, 260–290) |
| The same with `GSK_RENDERER=gl`, and with `cairo` | 140 ms and 80 ms (medians of 5) |
| The same with nothing in the file cache | 940 ms (one run) |
| Memory with an empty desk | 229 MB |
| Memory with 300 PDFs, just added, and after going through them all | 282 MB and 328 MB |

The start is what `PDFAPP_MEASURE_LAUNCH=1` prints: from the start of the process, so without the
time that Flatpak takes to prepare the sandbox. Memory is the app with its workers, each page
shared with other programs counted in part (PSS).

Scrolling over a thousand pages of a document of 5000 (`PDFAPP_MEASURE_PAGES=1`), one run each:

| Screen and window | Between two frames, middle | 99% | Finding and filling the places, middle |
|---|---|---|---|
| 1600 × 1000 at 75 Hz, window of 960 × 640 | 13.3 ms, every frame of the screen | 14.0 ms | 0.5 ms |
| 3840 × 2160 at 200%, window of 960 × 640 | 30 ms | 50 ms | 1.0 ms |
| 3840 × 2160 at 200%, window on the whole screen | 101 ms | 135 ms | 3.4 ms |

At 200% on the whole screen it is not smooth: drawing eight million pixels without a graphics card
takes most of the time. Moving a thousand pages took 3 to 19 ms, and they were on screen within
80 ms.

The first page and the memory were also measured on GitHub's virtual machines, on a screen without a
monitor (X11) and with GTK drawing by the processor. This memory is not comparable with that of the
desktop above, where GTK draws in another way.

| Measure | x64 | ARM64 |
|---|---|---|
| First page of a 100 page PDF, the first time | 65 ms | 51 ms |
| The four times after | 62–65 ms | 48–63 ms |
| Memory with an empty desk | 108 MB | 130 MB |
| With one PDF of 100 pages: app + workers | 113 + 11 MB | 136 + 12 MB |
| With 300 PDFs of 2 pages: app + workers | 123 + 34 MB | 141 + 35 MB |

#### The editor of the pages

2026-12-30, in a container on the Apple M4 Pro above, on a screen without a monitor (X11), **without a
graphics card**, while other programs were being built. With GL the processor does the work of the card
(llvmpipe), so those numbers say nothing of a real one. `linux/tools/ui.sh editor WIDTH HEIGHT SCALE`, the app
built in release, one run each, on the document of 100 pages of text.

| Window, scale, how GTK paints | Page seen, sharp | Dragging one of 20 objects: middle, 99%, longest | Zoom: seen, sharp | Scrolling: middle, 99%, longest |
|---|---|---|---|---|
| 1200 × 800, 100%, cairo | 35, 54 ms | 16.7, 18.6, 21.8 ms | 9–13, 93–106 ms | 16.8, 18.5, 19.6 ms |
| the same, GL | 51, 65 ms | 16.7, 19.3, 19.8 ms | 13–16, 86–117 ms | 16.8, 18.0, 18.4 ms |
| 1600 × 1000, 100%, cairo | 31, 48 ms | 16.7, 19.2, 23.7 ms | 19–32, 90–177 ms | 16.7, 21.5, 90.9 ms |
| the same, GL | 126, 161 ms | 16.7, 25.2, 34.0 ms | 15–18, 104–125 ms | 16.9, 18.2, 18.9 ms |
| 1200 × 850, 200%, cairo | 90, 178 ms | 16.7, 20.2, 23.1 ms | 14–25, 127–177 ms | 16.8, 21.6, 42.0 ms |
| the same, GL | 58, 107 ms | 16.7, 18.5, 19.6 ms | 19–21, 134–186 ms | 16.8, 19.4, 21.5 ms |

The targets are a page seen in 200 ms, no frame over 33 ms while something is dragged, and a sharp zoom in
200 ms. One frame of 232 was over it, of 34.0 ms, with GL done by the processor. 

The same on a whole screen of 3840 × 2160 at 200%, on 2026-12-31, three runs each:

| How GTK paints | Page seen, sharp | Dragging: middle, 99%, longest | Zoom to 200%, to 100%, to 400%: sharp | Scrolling: middle, 99%, longest |
|---|---|---|---|---|
| cairo | 84–89, 226–294 ms | 16.7, 18.9–24.3, 19.5–28.7 ms | 330–410, 110–160, 192–225 ms | 16.7, 19.2–21.2, 20.2–26.5 ms |
| GL | 85–92, 243–277 ms | 16.7, 17.8–18.3, 19.0–24.2 ms | 260–295, 161–196, 242–278 ms | 16.7–20.6, 20.0–27.1, 23.9–29.5 ms |

There the sharp zoom does **not** meet its target of 200 ms. The answer is at once (23 to 87 ms), with the picture
of before made larger.

The start did not change: 130 ms before the editor and 130 ms with it (medians of 10, one after the other).

Writing in a text, on 2026-12-31, window of 1200 × 800 at 100%, three runs each. A letter is typed near the start
of one paragraph, so that all the lines after it move; its time is from the key to the end of the frame that shows it:

| Letters in the text | cairo: middle, longest | GL: middle, longest |
|---|---|---|
| 1,000 | 13–14, 20–23 ms | 14–16, 24–28 ms |
| 100,000 | 19–20, 38–47 ms | 21–22, 35–40 ms |

With cairo it was 70 ms in the middle with 100,000 letters, when GTK went through the outlines of all the letters in
sight at every frame.

### What is added to a page

`cargo run --release -p pdfapp-page --example speed`: the work an app does at every frame of the page
editor, without painting. 2026-12-30, Apple M4 Pro, one run of 200 times each, with other builds
going on (load average about 9). A frame of a 60 Hz screen lasts 16 ms.

| Action | Median | Longest |
|---|---|---|
| Laying out 2,000 characters in a box | 0.07 ms | 0.18 ms |
| The same with accents, mixed scripts and missing letters | 0.19 ms | 0.28 ms |
| A key in the longest text there can be, 100,000 bytes: laid out, drawn, the caret | 3.9 ms | 4.8 ms |
| Drawing 500 objects of every kind, one in five a text | 1.5 ms | 1.6 ms |
| Finding what is under the pointer among 500 objects | 0.01 ms | 0.04 ms |
| Alignment guides against 500 objects | 0.01 ms | 0.02 ms |
| Reading a list of 500 objects from JSON | 0.49 ms | 0.59 ms |
| First text, reading the font | 0.01 ms | 0.40 ms |

`cargo run --release -p pdfapp-desk --example editor_speed`: all that an app does after an event in the
editor, without painting and without the engine: the event, the new frame, and what changed since the last.
The document has 1,000 pages and 500 objects on the page in sight; the window is 1,500 × 900 at 200%.
Same day and computer, with other builds going on, 200 times each.

| Event | Median | Longest |
|---|---|---|
| The pointer moves and nothing is pressed | 0.03 ms | 1.7 ms |
| One of the 500 objects is dragged | 0.03 ms | 0.12 ms |
| All the 500 are dragged together | 0.21 ms | 0.32 ms |
| Ten movements of the pen, in a line of up to 2,000 points | 0.90 ms | 2.2 ms |
| A letter in a text | 0.04 ms | 0.09 ms |
| A letter in a text of 100,000 letters (2026-12-31) | 4.8 ms | 13.8 ms |
| The list of the 500 objects for a screen reader | 0.11 ms | 0.15 ms |
| Undo | 0.09 ms | 0.10 ms |
| A step of the wheel, five pages further | 0.01 ms | 0.04 ms |
| A step of the zoom | 0.03 ms | 0.08 ms |

After scrolling through the whole document the pictures kept take 255 MB, which is their limit.

For that letter an app has to make again the paths of 281 letters at most, and not of all of them.

`cargo run --release -p pdfapp-desk --example stroke_speed`: a line drawn by hand, all over a page. The
first time is of a movement of the pen (the event, the new frame, and what changed since the last), the
median of the last 100. 2026-12-31, same computer. Before, all the line was made again at each movement.

| Points in the line | 100 | 1,000 | 6,000 | 50,000 |
|---|---|---|---|---|
| A movement, before | 0.02 ms | 0.33 ms | 2.58 ms | not measured |
| A movement, opaque line | 0.01 ms | 0.01 ms | 0.01 ms | 0.01 ms |
| A movement, transparent line | 0.01 ms | 0.02 ms | 0.08 ms | 0.38 ms |
| The pen goes up, before | 0.23 ms | 0.51 ms | 3.59 ms | not measured |
| The pen goes up | 0.22 ms | 0.31 ms | 1.6 ms | 3.8 ms |
| The pointer moves over the line, before | 0.00 ms | 0.28 ms | 2.16 ms | not measured |
| The pointer moves over the line | 0.00 ms | 0.01 ms | 0.05 ms | 0.40 ms |

What is to be painted again at a movement is at most 51,000 square units of the window, a tenth of the page; it
was all that the line covers. A line is one object however long it is. A transparent line is painted as one, so its parts are put together at each movement.

The fonts add 4.4 MB to a program that writes text, and the code around them 1.3 MB: 5.6 MB, or 3.0 MB
compressed. A program that only reads and checks a list, without using the fonts, grows by 0.15 MB.
The packages for the Mac have the fonts in a folder instead, once for all the programs and both processors: the
disk image went from 32.3 to 25.5 MB and the command line archive from 19.1 to 16.7 MB. The app reads and checks
them when the editor opens for the first time, in 6 ms; the worker only those it writes with. The installer for
Windows compresses the same bytes once, so there it would gain nothing, and the Flatpak 1.5 MB.
The start does not change: an empty program with all this inside starts in 2.3 ms like one without
(median of 300, on the Mac; not measured on Windows and Linux).

### Images shown and saved

`cargo run --release -p pdfapp-engine --example picture_speed <images>` measures them: an image of 6000 x 5000 pixels,
a photo or pages of text, on a Mac with 14 processors. "Hurried" is a PNG as an app writes it while a person waits
(the fastest level). Before, transparency was compressed only to be unpacked at once.

| PNG | MB | Shown, 1024 pixels | before | In a document | before | MB there | before |
|---|---|---|---|---|---|---|---|
| photo, hurried | 34.0 | 168 ms | 347 ms | 469 ms | 428 ms | 30.7 | 34.0 |
| photo, well compressed | 29.1 | 176 ms | 280 ms | 145 ms | 411 ms | 29.1 | 29.1 |
| photo with transparency, hurried | 41.5 | 222 ms | 5,969 ms | 497 ms | 6,179 ms | 31.0 | 31.9 |
| photo with transparency, not compressed | 120.0 | 110 ms | 5,770 ms | 389 ms | 6,016 ms | 31.0 | 31.9 |
| text, hurried | 8.6 | 94 ms | 95 ms | 77 ms | 152 ms | 1.8 | 8.6 |

With 4 threads the photos take 0.8 s to go in a document. "Before", the time in a document also had the writing of
it without compression, and the sizes are of the table below, or of the file.

The levels of zlib and the filters, on the photo with transparency (120 MB unpacked), in blocks of 1 MB on all the
processors:

| Level | "Up" only | The best of five for each row |
|---|---|---|
| 1 | 38.8 MB, 0.06 s | 37.2 MB, 0.06 s |
| 2 | 35.0 MB, 0.07 s | 33.0 MB, 0.07 s |
| 3 | 33.3 MB, 0.15 s | 31.3 MB, 0.14 s |
| 5 | 32.9 MB, 0.24 s | **31.0 MB, 0.24 s** |
| 6 | 31.9 MB, 0.68 s | 30.0 MB, 0.68 s |
| 8 | 31.2 MB, 1.54 s | 29.2 MB, 1.74 s |

What is saved has level 5 with the best filter: level 6 takes almost three times as long for 3%. What is only looked
at has level 2.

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
