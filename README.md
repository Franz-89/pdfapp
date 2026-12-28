# pdfapp

Tools for PDF files that work entirely on your own computer: merge, split, compress, protect and
more, like the websites that do these jobs, without giving your documents to anybody.

The name "pdfapp" is provisional and will change before the first release.

**Status: in development.** There are no downloads yet: to use it you build it yourself. All the
tools below work from the command line on macOS, Windows and Linux. There is also a native app for
the Mac. Windows and Linux have only the command line and the shared core for now; their apps come
later.

## The tools

| Command | What it does |
|---|---|
| `merge` | Joins PDFs and images into one PDF, in the order you choose |
| `split` | Divides a PDF into several files, by page ranges or every so many pages |
| `organize` | Reorders, rotates, deletes and inserts pages |
| `extract` | Takes some pages out into a new file, or one file each |
| `rotate` | Turns all the pages, or only some |
| `compress` | Makes a PDF smaller, at three levels |
| `images-to-pdf` | Makes a PDF from JPG and PNG images |
| `pdf-to-images` | Saves each page as an image, or the images inside the document |
| `protect` | Adds a password (AES-256) |
| `unlock` | Removes the password and the restrictions, if you know the password |
| `repair` | Recovers what it can from a damaged PDF |

## Privacy

The programs open no network connection: no uploads, no accounts, no telemetry, no update checks.
(Building them does download the libraries they are made of.)

Originals are never changed or overwritten. A result is a new file next to the original, such as
`document-rotated.pdf`, or in the folder you choose. Passwords are never taken as arguments and
are not stored.

## Build and use the command line

You need [Rust](https://rustup.rs/) and a C++ compiler (the Xcode command line tools, the Visual
Studio Build Tools or GCC). The Rust version is pinned in `rust-toolchain.toml`.

```sh
cargo xtask fetch-pdfium            # once: downloads PDFium, the library that draws pages
cargo build --release --workspace
```

The program is `target/release/pdfapp`. It needs `pdfapp-worker` beside it and finds PDFium in
`vendor/pdfium`, so run it from this folder's build.

```sh
target/release/pdfapp merge first.pdf second.pdf photo.jpg
target/release/pdfapp split --mode every --every 10 book.pdf
target/release/pdfapp organize --pages "3, 1-2r90" document.pdf
target/release/pdfapp compress --level strong --output small/ *.pdf
target/release/pdfapp protect document.pdf        # asks for the new password
```

- `pdfapp --help` lists the tools, `pdfapp compress --help` the options of one.
- `--output DIR` puts the results in another folder.
- `--json` prints the outcome of each file for other programs.
- A password is asked on the terminal, or read with `--password-stdin`.
- `--lang en` or `--lang it` chooses the language; without it, that of the system.
- The exit code is 0 when everything is done, 1 when at least one file failed, 2 for a mistake in
  the command, 130 when cancelled.

## Windows

For Windows 10 (22H2) and 11, with x64 or ARM processors: take the packages of yours. There are no
releases yet: they are made by the "Windows packages" workflow, or by `cargo xtask windows-package`
on Windows (it needs [Inno Setup 6](https://jrsoftware.org/isinfo.php); the result is in
`target/dist`).

- **Installer** (`…-setup.exe`): installs for you only, without an administrator. It adds a Start
  menu entry and offers the app in "Open with" for PDF, JPG and PNG files, without changing your
  default programs. The `pdfapp` command is added to your `PATH` (you can untick this): open a new
  terminal to use it. Uninstall from Settings, "Installed apps"; your settings are kept unless you
  ask to delete them.
- **Zip**: unpack it anywhere and run `pdfapp-desktop.exe`; the command line is `bin\pdfapp.exe`.
  Keep the files together. Settings are kept in the same place as with the installer.

The programs are not signed with a paid certificate, so Windows SmartScreen may warn you that it
"protected your PC". This only means that Windows does not know the publisher. If you trust where
the file comes from, choose "More info", then "Run anyway".

## The Mac app

It needs macOS 14 or later, and Xcode and Python 3 to build it.

```sh
macos/build.sh              # Apple Silicon and Intel, with the .dmg, in macos/build
macos/build.sh debug        # only for this Mac, quicker
```

Drop files on the window, choose a tool, set its options. Pages are chosen, moved, rotated and
deleted on a grid of previews, with undo. It speaks English and Italian.

The app is not notarized by Apple: the first time, macOS asks you to allow it in System Settings,
Privacy & Security, with "Open Anyway".

## Known limits

- **No Office files** (Word, Excel, PowerPoint), no OCR, and no editing of the text or images of a
  page yet.
- **A few PDFs cannot be opened** although other readers manage: one in our test collection has a
  broken index that the underlying library cannot rebuild, and Repair cannot save it either.
- **Attached files encrypted on their own** (the pages are not) are not supported without the
  password, and the program says so.
- **Forms that work only in Adobe Acrobat** (dynamic XFA) cannot be merged, split, organized or
  extracted: they do not contain their real pages.
- **A page that takes more than a minute to draw** is given up: PDF to images makes no images of
  that file, and says which page it was. A few hostile files have pages that never end.
- **Signatures** do not survive a change: the program tells you. PDF/A conformance and
  accessibility tags can be lost too, also with a notice.
- **Damage** is noticed when a file is opened. Damage inside a page or a photograph can pass
  unnoticed: after Repair, or after a warning that the original is damaged, compare the result.
- **Merge** of protected files gives a file without a password unless you set a new one. In
  `organize`, two files with different passwords give a result with the first one's, without a
  notice.
- **Extracting images** skips pictures written inside a page's drawing instructions. HEIC photos
  are accepted by the Mac app, not by the command line.
- **Not tried** on a real Intel Mac, on macOS 14, or on Windows and Linux with ARM processors.
  On Windows and Linux only the automatic tests have run.

## How it is made

```
  native apps        command line
        \               /
          pdfapp-core            tools, options, jobs, names, texts
               |
     pdfapp-worker processes     several at once
               |
          pdfapp-engine          qpdf, PDFium
```

- `crates/pdfapp-core`: what every interface shares. It never opens a PDF.
- `crates/pdfapp-worker`: a process that opens PDFs. If a broken file makes it crash, only that
  file fails.
- `crates/pdfapp-engine`: the tools, on top of [qpdf](https://qpdf.org/) and
  [PDFium](https://pdfium.googlesource.com/pdfium/).
- `crates/pdfapp-desk`: what a window is doing, without the window: files, options, pages, jobs. The
  apps for Windows and Linux will share it.
- `crates/pdfapp-cli`: the command line, built from the catalogue in the core.
- `crates/pdfapp-testkit`: PDFs made in code, for the tests.
- `macos`: the Mac app, in Swift and AppKit. `macos/ffi` joins it to the core.

To work on it, see [CONTRIBUTING.md](CONTRIBUTING.md). Speed measures and other notes are in
[docs](docs/README.md).

## Licence

The code is [0BSD](LICENSE): do what you want with it, no conditions.

What the programs are built from has its own permissive licences, which ask for their texts to
travel with the program. `cargo xtask licenses` (it needs Python 3) collects those of the command
line and the worker into `target/licenses`; the Mac app carries its own set inside it, and also
contains [UniFFI](https://github.com/mozilla/uniffi-rs), under the MPL. This software is based in
part on the work of the Independent JPEG Group.
