# pdfapp

Tools for PDF files that work entirely on your own computer: merge, split, compress, protect and
more. They do the jobs of the websites made for this, without giving your documents to anybody.

There is an app for the Mac, one for Windows, one for Linux, and a command line for all three. The
name "pdfapp" is provisional and will change before the first release.

**Status: in development. There is no public release yet.** To try it you build it yourself, or
take a package made by the automatic checks on GitHub: see [Get it](#get-it).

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
| `edit` | Adds text, images, highlights and shapes to the pages. In the Mac app and on [the command line](#add-text-images-and-shapes-to-a-page); not yet in the apps for Windows and Linux |

In the three apps you drop files on the window, choose a tool and set its options. For Organize,
Extract, Rotate and Split you see the pages one by one, and use the mouse or the keyboard. In
Organize you move, turn, copy and delete them; in the other three you choose pages, or where to
cut. You can undo. The apps speak English and Italian, and follow the light or
dark look of the system.

## Privacy

The programs open no network connection: no uploads, no accounts, no telemetry, no update checks.
(Building them does download the libraries they are made of.)

Originals are never changed or overwritten. A result is a new file next to the original, such as
`document-rotated.pdf`, or in the folder you choose. Passwords are never taken as arguments and
are not stored.

A JPG that becomes a page, or a part of one, leaves behind what the file says besides the picture:
where and when the photo was taken, the camera, the comments, the small copies. The picture itself is
not compressed again.

## Get it

There is nothing to download from a releases page yet. There are two ways.

- **A package from GitHub.** The automatic checks make the packages. Open a finished run under
  "Actions" and take the file under "Artifacts". You need to be signed in to GitHub, and the files
  are kept for 7 days, so there may be none at a given moment.
- **Build it yourself.** You need [Rust](https://rustup.rs/), a C++ compiler (the Xcode command
  line tools, the Visual Studio Build Tools or GCC) and Python 3. The Rust version is pinned in
  `rust-toolchain.toml`. The commands below run in the folder of the repository.

| System | Run to look in | Artifact |
|---|---|---|
| Mac | CI | `mac-app` |
| Windows | Windows packages | `windows-x64` or `windows-arm64` |
| Linux | Flatpak | `flatpak-x86_64` or `flatpak-aarch64` |
| Command line alone | Command line archives | `cli-<system>-<processor>` |

The programs are not signed with a paid certificate, so your system may warn you about them.

### Mac

For macOS 14 or later, Apple Silicon and Intel. The artifact holds a `.dmg`: open it and move the
app to Applications. To build it instead (this needs Xcode):

```sh
macos/build.sh              # both processors, the .dmg is in macos/build
```

The app is not notarized by Apple: the first time, macOS blocks it. Allow it in System Settings,
"Privacy & Security", with "Open Anyway".

### Windows

For Windows 10 22H2 and Windows 11. Take the package of your processor: in Settings, "System",
"About", "System type" says whether it is "x64-based" (take `x64`) or "ARM-based" (take `arm64`).

- **Installer** (`…-setup.exe`). It installs the app and the command line for you only, without an
  administrator. The app is offered in "Open with" for PDF, JPG and PNG files, without changing
  your default programs. Uninstall from Settings, "Installed apps"; your settings are kept unless
  you ask to delete them.
- **Zip.** Unpack it anywhere and run `pdfapp-desktop.exe`. Keep the files together. Settings are
  kept in the same place as with the installer.

To build both on Windows (this needs [Inno Setup 6](https://jrsoftware.org/isinfo.php)):

```sh
cargo xtask windows-package     # the result is in target/dist
```

Windows SmartScreen may warn you that it "protected your PC": it does not know the publisher. If
you trust where the file comes from, choose "More info", then "Run anyway".

On Windows 11 with **Smart App Control** turned on, unsigned programs can be blocked with no "Run
anyway": Microsoft says there is [no way to allow a single
app](https://support.microsoft.com/en-us/windows/smart-app-control-frequently-asked-questions-285ea03d-fa88-4d56-882e-6698afdb7003).
The only way then is to turn Smart App Control off, in the Windows Security app. That lowers the
protection of the whole computer: decide whether it is worth it to you.

### Linux

The app is a **Flatpak**, a package that runs on most distributions, inside a sandbox (a closed
space that sees only what it is allowed to). It is made for x86_64 and ARM64. With the file of the
artifact:

```sh
flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak install --user pdfapp-x86_64.flatpak     # or pdfapp-aarch64.flatpak
flatpak run io.github.franz_89.Pdfapp
```

It also downloads the GNOME runtime from Flathub, the libraries it runs on. To build and install it
yourself instead (this needs `flatpak` and `flatpak-builder`, and the first command above):

```sh
flatpak-builder --user --install --install-deps-from=flathub --force-clean \
    .flatpak-builder/app linux/flatpak/io.github.franz_89.Pdfapp.yml
```

What the package may do, and why:

| Permission | Why |
|---|---|
| Read and write your files, and `/tmp` and `/var/tmp` | A result is saved beside its original, wherever it is |
| Show windows (Wayland or X11) and use the graphics card | To draw the app |
| Ask the file manager to show a file | "Show in File Manager" |

It has **no access to the network**.

The sandbox keeps a few folders to itself, such as `/dev/shm`, `/etc` and `/usr`: the app and the
command line say that they cannot see a file there, and refuse to save there.

## The command line

The program is `pdfapp`. It does all the tools above from a terminal or from a script.

### Install it

- **Mac, with the app.** Move the app to Applications, open it and choose **Install Command Line
  Tool…** in the app menu. It makes `/usr/local/bin/pdfapp` point to the program inside the app.
  When only an administrator can write there, it shows the command to copy and run in Terminal:
  the app never asks for your password. The same menu item removes it. It does not touch a
  `pdfapp` that something else put there.
- **Windows, with the installer.** It adds `pdfapp` to your `PATH` (you can untick this): open a
  new terminal to use it. With the zip, the program is `bin\pdfapp.exe`.
- **Linux, with the Flatpak.** The command is in the package as `pdfapp-cli`, because `pdfapp` is
  the app. This line in `~/.bashrc` gives it the usual name:

  ```sh
  alias pdfapp='flatpak run --command=pdfapp-cli io.github.franz_89.Pdfapp'
  ```

  Started in a folder that the sandbox does not have, such as `/var/log`, it runs in your home
  folder instead, and takes relative paths from there.

#### The command line alone

For a server, or if you do not want the app, there is an archive
`pdfapp-cli-<version>-<system>-<processor>` (`.tar.gz` for macOS and Linux, `.zip` for Windows).
Take it from the artifacts above, or make it on the system it is for:

```sh
cargo xtask cli-archive         # the result is in target/dist
```

Unpack it where you like and keep its files together. Then:

- **macOS** (Apple Silicon and Intel, macOS 14 or later). macOS blocks a downloaded program that is
  not notarized. If you trust where the archive comes from, remove the mark of the download, then
  link the program into a folder of your `PATH`:

  ```sh
  xattr -dr com.apple.quarantine pdfapp-cli-0.1.0-macos-universal
  sudo mkdir -p /usr/local/bin
  sudo ln -s "$PWD/pdfapp-cli-0.1.0-macos-universal/pdfapp" /usr/local/bin/pdfapp
  ```

- **Linux** (x86_64 and ARM64, glibc 2.35 or later: Ubuntu 22.04, Debian 12, Fedora 36 and newer).
  `~/.local/bin` must be in your `PATH`:

  ```sh
  mkdir -p ~/.local/bin
  ln -s "$PWD/pdfapp-cli-0.1.0-linux-x86_64/pdfapp" ~/.local/bin/pdfapp
  ```

- **Windows** (x64 and ARM64). Add the unpacked folder to your `PATH`: in Settings, "Edit
  environment variables for your account", `Path`, "New". Then open a new terminal.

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

### Add text, images and shapes to a page

`edit` writes on the pages what a file in JSON says: text, images, highlights, shapes and lines drawn
by hand. The original content of the pages stays as it is. In the Mac app you do the same on the pages
themselves, with the mouse or the keyboard.

```sh
pdfapp edit contract.pdf --edits approved.json       # makes contract-edited.pdf
```

`approved.json`, for example, with `stamp.png` in the same folder:

```json
{
  "version": 1,
  "images": ["stamp.png"],
  "objects": [
    {
      "page": 1,
      "placement": {
        "center": { "x": 200, "y": 100 },
        "size": { "width": 300, "height": 40 }
      },
      "content": { "text": { "text": "Approved\nMario Rossi", "size": 14, "bold": true } }
    },
    {
      "page": 1,
      "placement": {
        "center": { "x": 400, "y": 700 },
        "size": { "width": 120, "height": 60 },
        "angle": 350
      },
      "opacity": 0.8,
      "content": { "image": 0 }
    },
    {
      "page": 1,
      "placement": {
        "center": { "x": 300, "y": 300 },
        "size": { "width": 200, "height": 16 }
      },
      "content": { "highlight": {} }
    },
    {
      "page": 1,
      "placement": { "from": { "x": 100, "y": 500 }, "to": { "x": 250, "y": 450 } },
      "content": {
        "shape": { "kind": "arrow", "stroke": { "color": "#d00000", "width": 2 } }
      }
    }
  ]
}
```

Measures are in points, 72 for each inch, on the page as you see it: they start from its top left corner
and `y` goes down. `version` is always 1. The paths of `images` start from the folder of the JSON
file, and an object uses an image by its place in the list, from 0. Objects are drawn in their order,
each over the ones before.

| Field | Meaning | When left out |
|---|---|---|
| `id` | a number from 1, not used by another object | a free one |
| `page` | the page of the original document, from 1 | required |
| `placement` | `center` (`x`, `y`) and `size` (`width`, `height`) of its box in points, and its `angle` in degrees, clockwise around the center. A line or an arrow can have `from` and `to` instead, its two ends | the angle is 0 |
| `opacity` | from 0, invisible, to 1 | 1 |
| `content` | one of those below, by its name | required |

| Content | Fields |
|---|---|
| `text` | `text`, of at most 100,000 bytes, and if needed `font` (`sans`, `serif`, `mono`), `bold`, `italic`, `size` (12), `color` (`#000000`), `align` (`left`, `center`, `right`), `line_spacing` (1). It starts at the top of the box and wraps at its width; what is taller than the box goes on below it |
| `image` | the index of the image, which fills the box |
| `highlight` | if needed `color` (`#ffe600`) and `quads`, lists of four corners `[x, y]` as parts of the box from 0 to 1. Without them, the whole box |
| `shape` | `kind` (`rectangle`, `ellipse`, `line`, `arrow`), and `stroke` (`color`, `width`), `fill` (a color) or both. A line and an arrow go from the middle of the left side of the box to the middle of the right one, and have only a `stroke` |
| `ink` | `strokes`, lists of points `[x, y]` as parts of the box from 0 to 1, `width` in points, and if needed `color` |
| `signature` | `{"image": 0}`, or `{"drawn": …}` with `strokes`, `width` in points, and if needed `color` and `drawn_size` (`width`, `height`): the pen gets thicker or thinner as the box changes from this size |

Colors are written `"#rrggbb"`. A mistake in the file is told with its line, or with the number of the
object and its field.

- The text is real text: it can be selected, copied and searched. It uses the fonts in the program,
  which have the Latin, Greek and Cyrillic letters. When a character is missing, nothing is written
  and the program says which one it is.
- A JPG goes in the PDF without being compressed again, and [without its private notes](#privacy).
- Form fields and annotations stay above what you add: a note says when they hide a part of it.
  Another one says when something is out of the page.
- After writing, the program looks for what it added as a reader would. If a page is broken in a way
  that would hide it, no file is made and the program says which page it is.

## Known limits

Of the tools:

- **No Office files** (Word, Excel, PowerPoint), no OCR, and no editing of the text or images that
  are already on a page yet.
- **A few PDFs cannot be opened** although other readers manage: one in our test collection has a
  broken index that the underlying library cannot rebuild, and Repair cannot save it either.
- **A page with a drawing instruction that lacks its values** is shown only up to there by Poppler, the
  engine of many Linux readers: what `edit` adds to such a page is not seen in those.
- **Attached files encrypted on their own** (the pages are not) are not supported without the
  password, and the program says so.
- **Forms that work only in Adobe Acrobat** (dynamic XFA) cannot be merged, split, organized,
  extracted or edited: they do not contain their real pages.
- **A page that takes more than a minute to draw** is given up: PDF to images makes no images of
  that file, and says which page it was. A few hostile files have pages that never end.
- **Signatures** do not survive a change: the program tells you. PDF/A conformance and
  accessibility tags can be lost too, also with a notice.
- **Damage** is noticed when a file is opened. Damage inside a page or a photograph can pass
  unnoticed: after Repair, or after a warning that the original is damaged, compare the result.
- **Merge** of protected files gives a file without a password unless you set a new one. In
  `organize`, two files with different passwords give a result with the first one's, without a
  notice.
- **Extracting images** skips pictures written inside a page's drawing instructions.
- **HEIC photos** are accepted by the Mac app only.

Of the apps:

- **Windows:** results cannot be dragged out of the window. A file that arrives while a job is
  running is added when you go on from the results.
- **Windows:** in the tests, on a slow ARM machine, the first click after the start was lost twice.
  The cause is not known; clicking again works.
- **Linux:** without a graphics card, scrolling pages is not smooth on a 4K screen at 200% with a
  large window. When you pick a choice in a list with the space bar, the Orca screen reader does not
  say that it is selected.
- **Windows and Linux:** if a network disk stops answering, a job that you stop ends only when the
  disk answers.

## What has not been tried

Much is checked by automatic tests, but these things have not been tried.

**Windows** has run only on GitHub's machines, which are virtual and have no graphics card
(Windows Server 2025 for x64, Windows 11 for ARM64).

- A real PC, a graphics card, a touch screen or a touchpad.
- Windows 10.
- Narrator, NVDA or JAWS listened to by a person: the tests read what they would be given, in every
  step of a whole way with the keyboard alone, and a free tool by Microsoft (Axe.Windows) finds no
  fault on 19 screens.
- The contrast themes chosen in the settings of Windows: they were tried with their colours only.
- Two screens with different scales, and a screen at 200%.
- The SmartScreen and Smart App Control warnings, an account that is not an administrator, and an
  update from an older version.
- Starting the app by name from the Win+R box.

**Linux** was tried by hand on one desktop only, GNOME 51 on Wayland (Fedora 45, ARM64) in a
virtual machine, with the mouse, the keyboard alone and the text of the Orca screen reader.

- A real computer with its graphics card, a touch screen, two screens.
- KDE and other desktops, other distributions, and x86_64 by hand.
- A desktop with an old file portal (the service that hands files to a sandbox; before version
  1.19). There the app should ask where to save.

**Mac**

- A real Intel Mac, and macOS 14.
- The command line archive on a clean Mac: the automatic check for it has not yet had a machine to
  run on.
- The warnings of macOS on an app or archive really downloaded.
- The "Install Command Line Tool…" menu item on the real `/usr/local/bin`.

## How it is made

```
   Mac app           Windows app      Linux app        command line
   macos/            windows/         linux/           pdfapp-cli
       \                  |                /              |
        +------------ pdfapp-desk --------+               |
                          |                               |
                     pdfapp-core -------------------------+
                          |
                pdfapp-worker processes
                          |
                    pdfapp-engine            qpdf, PDFium
```

- `pdfapp-core` is what every interface shares: the tools, their options, the jobs, the names of the
  results and the texts. It never opens a PDF.
- `pdfapp-page` is what can be added to a page (text, shapes, images) and how it looks. The command
  line reads it from a file and the engine writes it; it is also the base of the page editor of the
  apps.
- `pdfapp-worker` is a process that opens the PDFs; several run at once. If a broken file makes one
  crash, only that file fails.
- `pdfapp-engine` holds the tools, on top of [qpdf](https://qpdf.org/) and
  [PDFium](https://pdfium.googlesource.com/pdfium/).
- `pdfapp-desk` is what a window is doing, without the window: files, options, pages, jobs. The
  three apps draw what it says. The Mac app is in Swift, and reaches it through `macos/ffi`.

To work on it, see [CONTRIBUTING.md](CONTRIBUTING.md). Speed measures and other notes are in
[docs](docs/README.md).

## Licence

The code is [0BSD](LICENSE): do what you want with it, no conditions.

What the programs are built from has its own permissive licences, which ask for their texts to
travel with the program. `cargo xtask licenses` (it needs Python 3) collects those of the command
line and the worker into `target/licenses`. Every package carries the texts of what it contains.
The fonts of the page editor, [Liberation](https://github.com/liberationfonts/liberation-fonts), are
under the SIL Open Font License 1.1 and are not in the packages until a program uses them.
The Mac app also contains [UniFFI](https://github.com/mozilla/uniffi-rs), under the MPL. This
software is based in part on the work of the Independent JPEG Group.
