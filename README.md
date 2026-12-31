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
| `edit` | Adds text, images, highlights, shapes, drawings and a signature to the pages, and changes the lines and pictures already there: see [below](#edit-write-draw-and-sign-on-a-page) |

In the three apps you drop files on the window, choose a tool and set its options. For Organize,
Extract, Rotate and Split you see the pages one by one, and use the mouse or the keyboard. In
Organize you move, turn, copy and delete them; in the other three you choose pages, or where to
cut. You can undo. The apps speak English and Italian, and follow the light or
dark look of the system.

### Edit: write, draw and sign on a page

You open a contract, write your name and the date, put a logo, highlight a line, sign, and save. The
result is a new file; the original stays as it is. Choose **Edit**, the first of the tools: it works on
one document at a time and shows its pages large, one below the other.

| Tool | How it works |
|---|---|
| Text | Click and write. Font, size, bold, italic, color and alignment are in the panel on the right. Three fonts, which look like Arial, Times and Courier |
| Image | JPG and PNG, on the Mac HEIC and TIFF too. Chosen, dropped on the page or pasted |
| Highlight | Drag over the words: it follows the lines, and the words stay black. Where there are no words, as in a scan, it is a rectangle |
| Shapes | Rectangle, ellipse, line and arrow |
| Draw | Lines by hand, with the mouse, a finger or a pen |
| Signature | Drawn with the mouse or a pen, or from an image. After that, one click puts it on the page |

What you added can be moved, resized, turned, copied, put in front or behind, and undone. All of it can
be done with the keyboard too, except what is drawn by hand; the app has a list of the keys. If you
close with something that is not saved, the app asks. After saving you can go on, and save another file.

#### Change what is already on the page

The lines of text and the pictures of the document can be changed too.

- **A line of text:** click it and write. Drag it to move it. In the panel you change its size and
  color, and you can delete it.
- **A picture:** click it, then move, resize, turn or delete it, or replace it with another. A file
  dropped on the selected picture takes its place; dropped anywhere else, it is added.
- **A picture as large as the page**, such as a scan, is taken with a double click, so that you do
  not take it by mistake.
- **With the keyboard:** Tab goes from one thing to the next, Enter writes in the selected line, and
  Ctrl+J (⌘J on a Mac) goes between what you added and what was in the document.
- **Copy and cut:** a line is copied as text, a picture as a picture. Cutting also takes it away.

The app tells you what will not come out as you expect:

- When something cannot be done with a line or a picture, it says why, and what you can do instead.
- When the font of a line does not have a letter you write, the letter comes from a similar font.
- When a line or a picture is cut, goes off the page, goes over something near it or changes its
  look, and when what you deleted stays inside the file, it is said before you save.
- A link, a highlight or an underline made by a PDF reader over a line follows that line. A line
  drawn under the words as part of the page stays where it was.

Good to know before you start:

- **After saving, what you added is part of the page.** If you open the new file, it is no longer a
  separate thing that you can edit as before. Keep the original.
- **Form fields cannot be filled in:** they, and the notes of other programs, stay above what you add,
  and the app says when they hide something.
- **The signature is a drawing.** It does not have the value of a digital signature with a certificate.
- **Letters:** Latin, Greek and Cyrillic. There is no Arabic, Hebrew, Chinese, Japanese or Korean, and no
  emoji. The app names the characters it leaves out, and never saves an empty box in their place.
- **If the app itself crashes, what is not saved is lost.** On Linux, when the session ends without an
  answer, the app saves in a new file beside the original.

## Privacy

The programs open no network connection: no uploads, no accounts, no telemetry, no update checks.
(Building them does download the libraries they are made of.)

Originals are never changed or overwritten. A result is a new file next to the original, such as
`document-rotated.pdf`, or in the folder you choose. Passwords are never taken as arguments and
are not stored.

A signature is kept only if you ask the app to remember it. It is then in the folder of the settings: a file
that only your user can read, but not encrypted. A button deletes it.

A photo that you put in a PDF leaves behind what the file says besides the picture: where and when it was
taken, the camera, the comments, the small copies. A JPG is not compressed again.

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
by hand, and [changes to what is already there](#change-lines-and-pictures-from-a-file). What the file
does not name stays as it is. In the apps you do the same on the pages
themselves: see [Edit](#edit-write-draw-and-sign-on-a-page).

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

#### Change lines and pictures from a file

The same JSON file can have a list of `changes`, one at most for each line or picture:

```json
{
  "version": 1,
  "objects": [],
  "changes": [
    { "piece": { "page": 1, "index": 0 }, "was": { "line": "Mario" }, "to": "gone" },
    {
      "piece": { "page": 1, "index": 4 },
      "was": { "line": "Total 100" },
      "to": { "line": { "text": "Total 120", "moved": { "x": 3, "y": -4 }, "scale": 1.5, "color": "#ff0000" } }
    }
  ]
}
```

- `piece` says which one: the page, from 1, and `index`, its place among all the lines and pictures of
  the page in the order in which they are drawn, from 0.
- `was` is what is there now: `{"line": "its text"}` or `{"picture": [width, height]}` in pixels. When
  something else is there, nothing is changed.
- `to` is `"gone"`, or `{"line": …}` with any of `text`, `moved`, `scale` and `color`, or
  `{"picture": …}` with a `placement` as above and, to replace it, `image`.

**There is no command yet that lists the lines and pictures of a page**, so `index` and `was` are hard
to write by hand.

## Known limits

Of the tools:

- **No Office files** (Word, Excel, PowerPoint) and no OCR.
- **Deleting is not redaction**, a safe removal of secrets. The words of a deleted line can still be in
  the bookmarks, the title, the notes and the attached files of the document. A picture that stays in
  the file is told.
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
- **A turned image** that is in a PDF is shown about a third of a point out of its place, also by PDF to
  images. In the PDF it is right.
- **HEIC photos** are accepted by the Mac app only.
- **What `edit` adds** is not described for screen readers in the new file; a notice says so.

Of changing what is already on a page:

- **Line by line:** text does not flow from one line to the next, and a paragraph is not rearranged.
- **Arabic, Hebrew, Chinese, Japanese, Korean and vertical text cannot be rewritten.** Such a line can
  mostly still be moved, resized, colored and deleted. With some Chinese, Japanese and Korean fonts nothing can
  be done with it, and the app says so.
- **The text of a scan** is part of the picture and cannot be changed, also when you can select or
  search it in other programs.
- **No bold or italic** for a line that is already there.
- **Only lines and pictures.** Shapes drawn by the document cannot be taken, and a drawing made of
  many parts is not offered as one thing.
- **A line that grows out of the window** while you write is not followed: the page does not scroll
  by itself.
- **Screen readers** and Tab go through the lines of a page before its pictures.
- **Windows:** after writing in a line, highlights that are in the document can be missing on the
  screen for a moment. The saved file is right.
- **A color scan of a whole page at 600 dots per inch** takes about 0.3 seconds to be drawn again
  after a change.
- **A file made on purpose to be heavy** can take some 4 GB of memory while one of its lines is
  changed.

Of the apps:

- **Windows:** results cannot be dragged out of the window. A file that arrives while a job is
  running is added when you go on from the results.
- **Linux:** without a graphics card, on a 4K screen at 200% with a large window, scrolling pages is not
  smooth, and in Edit a page made larger takes up to 0.4 seconds to become sharp.
- **Linux on X11:** an image of more than 16 MB copied in another GTK program does not arrive when you paste
  it. It is a limit of GTK 4.24.2: use the file instead.
- **Windows:** in a text of about 100,000 letters without paragraphs, a letter that makes the lines wrap
  again can come up to a tenth of a second late.
- **Linux:** when you pick a choice in a list with the space bar, the Orca screen reader does not say
  that it is selected.
- **Windows and Linux:** if a network disk stops answering, a job that you stop ends only when the
  disk answers.

## What has not been tried

Much is checked by automatic tests, but these things have not been tried by a person, or on real devices.

**On every system**, about Edit:

- The saved files in Adobe Acrobat. They were compared with the page on the screen using other programs.
- A real pen, a real touch screen, and gestures on a touchpad.
- A PDF/A file after its lines or pictures were changed.
- Screen readers by ear (VoiceOver, Narrator, NVDA, JAWS, Orca): the tests read what they are given.
- Input methods, for languages that make a word from several keys: the tests tried only Japanese, on Linux and
  on Windows for x64. Not Chinese or Korean, nor fcitx on Linux.
- Dictation, the panels with emoji, a real French keyboard, and pasting to and from Word, Excel and other real
  programs.

**Windows** has run only on GitHub's machines, which are virtual and have no graphics card (Windows
Server 2025 for x64, Windows 11 for ARM64).

- A real PC with its graphics card, Windows 10, two screens with different scales, a screen at 200%, and Edit
  at 175%.
- Another window that opens over the app while you drag something in Edit.
- The contrast themes chosen in the settings of Windows: only their colors were tried.
- The SmartScreen and Smart App Control warnings, an account that is not an administrator, an update
  from an older version, and starting the app by name from the Win+R box.

**Linux** was tried by hand only before Edit was there, on GNOME 51 with Wayland (Fedora 45, ARM64) in a
virtual machine. Edit has run only in the tests, without a graphics card: on X11, and with simulated fingers on
Wayland.

- Edit by hand on Wayland, on a real graphics card, at scales such as 125% and 150%, and at the end of a real
  session.
- A hand that leans on the screen while a pen draws.
- A real computer, two screens, KDE and other desktops, other distributions, and x86_64 by hand.
- A desktop with an old file portal (the service that hands files to a sandbox; before version
  1.19). There the app should ask where to save.

**Mac**

- An Intel Mac, and macOS 14.
- Pictures dragged from Photos or from a browser; high contrast and larger text of the system in Edit.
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
- `pdfapp-page` is what can be added to a page and how it looks: the apps paint it and the engine writes it,
  so that what you see is what is saved.
- `pdfapp-worker` is a process that opens the PDFs; several run at once. If a broken file makes one
  crash, only that file fails.
- `pdfapp-engine` holds the tools, on top of [qpdf](https://qpdf.org/) and
  [PDFium](https://pdfium.googlesource.com/pdfium/).
- `pdfapp-desk` is what a window is doing, without the window: files, options, pages, jobs, and the
  page editor. The three apps draw what it says. The Mac app is in Swift, and reaches it through `macos/ffi`.

To work on it, see [CONTRIBUTING.md](CONTRIBUTING.md). Speed measures and other notes are in
[docs](docs/README.md).

## Licence

The code is [0BSD](LICENSE): do what you want with it, no conditions.

What the programs are built from has its own permissive licences, which ask for their texts to
travel with the program. `cargo xtask licenses` (it needs Python 3) collects those of the command
line and the worker into `target/licenses`. Every package carries the texts of what it contains.
The fonts of the page editor, [Liberation](https://github.com/liberationfonts/liberation-fonts), are
under the SIL Open Font License 1.1.
The Mac app also contains [UniFFI](https://github.com/mozilla/uniffi-rs), under the MPL. This
software is based in part on the work of the Independent JPEG Group.
