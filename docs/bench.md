# Speed measures

The design sets speed targets on an Apple M4 Pro. This page says how to measure them and what was
measured. Nothing here is estimated: a target that cannot be measured yet says so.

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
- 100 A4 pages of colour scans at 300 dpi, about 1.1 MB each;
- the same scans split into 10 files of 10 pages.

A baseline is only comparable on the same computer, so none is kept in the repository. Close
other heavy programs first.

## What each measure times

- **First page:** from starting the engine (so from starting a new worker process) to having the
  pixels of page 1, drawn 1600 pixels high, of the 100 page text document.
- **Merge** and **compress:** from submitting the job to a new engine until it finishes, which
  includes starting the workers and writing the result on disk. Compress uses the recommended
  level. Merge copies the pages as they are, without recompressing.
- **Start to usable window:** measured by the Mac app itself, not by `cargo xtask bench`: started
  with `PDFAPP_MEASURE_LAUNCH=1`, it prints the milliseconds and quits.

The file cache of the system is warm: the documents are not read from a cold disk.

## Results

2026-12-28, Apple M4 Pro (14 cores, 24 GB), macOS 27.3, two series of
`cargo xtask bench --runs 9`, one after the other. The computer was also busy with other builds
and a virtual machine (load average 3.6 to 7.4).

| Action | Median | Range | Target | |
|---|---|---|---|---|
| First page of a 100 page PDF, with worker start | 26 ms and 26 ms | 26–208 ms | under 200 ms | met; one run of 18 over |
| Merge 10 PDFs, 109 MB in total | 50 ms and 41 ms | 35–136 ms | under 1 s | met |
| Compress 100 scanned pages at 300 dpi | 639 ms and 644 ms | 628–650 ms | under 5 s | met |
| Start to usable window of the Mac app | about 190 ms | | under 300 ms | met, except the first launch |

The Mac app's launch time is measured by the Mac agent (about 190 ms median, first launch after a
build 500-780 ms): that first launch misses the target.

Nothing was measured on Windows, Linux or an Intel Mac, or with the documents on a cold disk.

### Compress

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
