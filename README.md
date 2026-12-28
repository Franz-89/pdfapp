# pdfapp

Tools for PDF files that work entirely on your own computer: merge, split, compress, protect and
more, like the websites that do these jobs, without giving your documents to anybody.

The name "pdfapp" is provisional and will change before the first release.

**Status: in development.** There are no releases yet: to use it you build it yourself. All the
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

## The command line

The program is `pdfapp`. It does all the tools above, on macOS, Windows and Linux, from a terminal
or from a script.

### Install it

**With the Mac app.** Move the app to Applications, open it and choose **Install Command Line
Tool…** in the app menu. It makes `/usr/local/bin/pdfapp` point to the program inside the app. When
only an administrator can write there, it shows the command to copy and run in Terminal: the app
never asks for your password. The same menu item removes it. It does not touch a `pdfapp` that
something else put there.

**With the Windows installer** (`…-setup.exe`, for Windows 10 22H2 and 11). Take the one of your
processor: in Settings, "System", "About", "System type" says whether it is "x64-based" (take `x64`)
or "ARM-based" (take `arm64`). It installs the app and the command line for you only, without an
administrator, and adds `pdfapp` to your `PATH` (you can untick this): open a new terminal to use
it. The app is offered in "Open with" for PDF, JPG and PNG files, without changing your default
programs. Uninstall from Settings, "Installed apps"; your settings are kept unless you ask to delete
them.

**With the Windows zip**, without installing: unpack it anywhere and run `pdfapp-desktop.exe`; the
command line is `bin\pdfapp.exe`. Keep the files together. Settings are kept in the same place as
with the installer.

There are no releases yet: both are made by the "Windows packages" workflow, or by
`cargo xtask windows-package` on Windows (it needs [Inno Setup 6](https://jrsoftware.org/isinfo.php);
the result is in `target/dist`). The programs are not signed with a paid certificate, so Windows
SmartScreen may warn you that it "protected your PC": it does not know the publisher. If you trust
where the file comes from, choose "More info", then "Run anyway".

On Windows 11 with **Smart App Control** turned on, unsigned programs can be blocked with no "Run
anyway": Microsoft says there is [no way to allow a single
app](https://support.microsoft.com/en-us/windows/smart-app-control-frequently-asked-questions-285ea03d-fa88-4d56-882e-6698afdb7003).
The only way then is to turn Smart App Control off, in the Windows Security app, which lowers the
protection of the whole computer: decide whether this is worth it to you.

**With the Flatpak** (the Linux app package, x86_64 and ARM64; CONTRIBUTING.md says how to get
one). The command is in the package as `pdfapp-cli`, because `pdfapp` is the app. It takes paths
from the folder it is started in and writes the results beside the originals. The alias, in
`~/.bashrc`, gives it the usual name:

```sh
flatpak run --command=pdfapp-cli io.github.franz_89.Pdfapp compress file.pdf
alias pdfapp='flatpak run --command=pdfapp-cli io.github.franz_89.Pdfapp'
```

Its sandbox keeps a few folders to itself, such as `/dev/shm`, `/etc` and `/usr`: the command says
that it cannot see a file there, and refuses to save there. `/tmp` is that of the system.

**With the archive of the command line alone**, `pdfapp-cli-<version>-<system>-<processor>`
(`.tar.gz` for macOS and Linux, `.zip` for Windows). There are no releases to download yet: the
archives are made by the "Command line archives" workflow, or by `cargo xtask cli-archive` on the
system they are for. Unpack it where you like and keep its files together: the program needs the
worker and PDFium beside it.

- **macOS** (Apple Silicon and Intel, macOS 14 or later): the programs are not notarized by Apple,
  so macOS blocks them when they were downloaded. If you trust where the archive comes from, remove
  the mark of the download, then link the program into a folder of your `PATH`:

  ```sh
  xattr -dr com.apple.quarantine pdfapp-cli-0.1.0-macos-universal
  sudo mkdir -p /usr/local/bin
  sudo ln -s "$PWD/pdfapp-cli-0.1.0-macos-universal/pdfapp" /usr/local/bin/pdfapp
  ```

- **Linux** (x86_64 and ARM, with glibc 2.35 or later: Ubuntu 22.04, Debian 12, Fedora 36 and
  newer). `~/.local/bin` must be in your `PATH`:

  ```sh
  mkdir -p ~/.local/bin
  ln -s "$PWD/pdfapp-cli-0.1.0-linux-x86_64/pdfapp" ~/.local/bin/pdfapp
  ```

- **Windows** (x64 and ARM): add the unpacked folder to your `PATH`, in Settings, "Edit
  environment variables for your account", `Path`, New. Then open a new terminal. Nothing else to
  install.

### Use it

```sh
pdfapp merge cover.pdf report.pdf photo.jpg          # one PDF, in this order
pdfapp split --mode every --every 10 book.pdf        # files of ten pages each
pdfapp organize --pages "3, 1-2r90" document.pdf     # page 3 first, then 1 and 2 turned
pdfapp compress --level strong --output small -- *.pdf # all of them, into a folder that exists
pdfapp protect contract.pdf                          # asks for the new password, twice
pdfapp rotate --angle 180 -- -draft.pdf              # a name that starts with a hyphen
```

In a script:

```sh
# The password on the standard input, never among the arguments.
printf '%s\n' "$PASSWORD" | pdfapp unlock --password-stdin locked.pdf

# The outcome of each file for another program; here with jq.
pdfapp compress --json -- *.pdf | jq -r '.files[] | select(.error == null) | .outputs[]'

# The exit code says how it went.
if ! pdfapp repair --output repaired damaged.pdf; then echo "not repaired"; fi
```

- With `*`, write `--` first: a file whose name starts with `-` would be taken for an option. The
  program refuses such a name without it.
- `pdfapp --help` lists the tools, `pdfapp compress --help` the options of one.
- A result is a new file next to the original, or in the folder given with `--output`.
- `--json` prints the outcome of each file, with the codes of errors and notices.
- A password is asked on the terminal, or read with `--password-stdin`. A new one, for `protect`,
  with `--new-password-stdin`.
- The progress is shown only on a terminal. In a pipe there are only results, and errors on the
  standard error.
- `--lang en` or `--lang it` chooses the language; without it, that of the system.
- The exit code is 0 when everything is done, 1 when at least one file failed, 2 for a mistake in
  the command, 130 when cancelled.

## Build it

You need [Rust](https://rustup.rs/) and a C++ compiler (the Xcode command line tools, the Visual
Studio Build Tools or GCC). The Rust version is pinned in `rust-toolchain.toml`.

```sh
cargo xtask fetch-pdfium            # once: downloads PDFium, the library that draws pages
cargo build --release --workspace
cargo xtask cli-archive             # the archive for this system, in target/dist
```

The command line built this way is `target/release/pdfapp`. It needs `pdfapp-worker` beside it and
finds PDFium in `vendor/pdfium`. The archive needs Python 3, for the licence texts.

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
- **Not tried** on a real Intel Mac or on macOS 14. On Windows only the automatic tests have run.
  With ARM processors they cover the command line, not every tool.
- **On Linux** the app was tried by hand on one desktop, GNOME 51 on Wayland (Fedora 45, ARM64), in
  a virtual machine: with the mouse, with the keyboard alone, and reading what the Orca screen
  reader would say. Not tried: a real computer with its graphics card, a touch screen, two screens,
  other desktops such as KDE, and other distributions.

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
line and the worker into `target/licenses`, and the archives carry them; the Mac app carries its own set inside it, and also
contains [UniFFI](https://github.com/mozilla/uniffi-rs), under the MPL. This software is based in
part on the work of the Independent JPEG Group.
