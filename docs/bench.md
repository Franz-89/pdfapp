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
  level.

The file cache of the system is warm: the documents are not read from a cold disk.

## Results

2026-12-27, Apple M4 Pro (14 cores, 24 GB), macOS 27.3, `cargo xtask bench --runs 7`. The computer
was also busy with other builds (load average about 5).

| Action | Median | Range | Target |
|---|---|---|---|
| First page of a 100 page PDF, with worker start | 30 ms | 26–76 ms | under 200 ms |
| Merge 10 PDFs, 109 MB in total | not measurable yet: the tool is not implemented | | under 1 s |
| Compress 100 scanned pages at 300 dpi | 1617 ms (measured 2026-12-28, see below) | 1556–1866 ms | under 5 s |
| Start to usable window | not measurable yet: there is no app | | under 300 ms |

### Compress

2026-12-28, same computer, with a load average between 8 and 12 from other programs: `cargo xtask
bench --runs 7`, then one run of the command line in release on the same 100 scans (109 MB) for
each level. The worker's memory was sampled every 30 ms.

| Level | Size of the result | Time | Peak memory |
|---|---|---|---|
| Light | 78.5 MB | 4.6 s | 1.2 GB |
| Recommended | 34.5 MB | 2.1 s | 740 MB |
| Strong | 16.0 MB | 1.4 s | 590 MB |

JPEG is written by `mozjpeg-rs`. The previous encoder, `jpeg-encoder`, at settings that look the
same, gave files about 15% larger (92.6, 40.6 and 19.0 MB) in less time (1.1, 0.7 and 0.5 s).
The smaller files are also slower to draw: with PDFium, 12.5 ms per page instead of 7.8 on the
first 30 pages of the Recommended result.
