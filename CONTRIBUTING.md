# Contributing

By contributing you agree to release your work under the [0BSD](LICENSE) license, like the rest
of the project.

This page is for whoever changes the program: [what you need](#setup), [the checks](#checks), [the
rules](#rules), then a chapter for each part. How the parts fit together is in the
[README](README.md#how-it-is-made).

| To change | Look in | Read below |
|---|---|---|
| What a tool does | `crates/pdfapp-engine/src/tools` | [Adding or changing a tool](#adding-or-changing-a-tool) |
| Its options, its texts | `crates/pdfapp-core` | the same |
| The command line | `crates/pdfapp-cli` | |
| What the apps do, whatever the system | `crates/pdfapp-desk` | [What the apps share](#what-the-apps-share) |
| The page editor | `crates/pdfapp-page`, `crates/pdfapp-desk/src/editor` | [The page editor](#the-page-editor) |
| The apps | `macos`, `linux`, `windows` | [Mac](#the-mac-app), [Linux](#the-linux-app), [Windows](#the-windows-app) |
| Packages, licenses | `xtask`, and the folder of each app | [Packages and licenses](#packages-and-licenses) |

## Setup

You need [Rust](https://rustup.rs/) (the version is pinned in `rust-toolchain.toml`), a C++
compiler and Python 3. The license check also needs `cargo install cargo-deny --locked`.

```sh
git config core.hooksPath .githooks   # once per clone: refuses commits with unformatted Rust
cargo xtask fetch-pdfium              # once per clone or worktree: PDFium, in vendor/pdfium
```

To use a PDFium that is somewhere else, set `PDFAPP_PDFIUM_DIR` to its folder. With `CARGO_TARGET_DIR`
out of the repository it is needed: the worker looks for PDFium beside `target`.

## Checks

A pull request needs these to pass, from the root of the repository. The Mac and the Linux app have
their own workspace, with their own checks: see their chapters.

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace                # or: cargo nextest run --workspace
cargo deny check licenses
```

Run the tests of the whole workspace: some need the worker, which is another package, and an old one
gives confusing results. `PDFAPP_WORKER_STDERR=1` shows what the workers print.

CI (`.github/workflows/ci.yml`) runs the checks on macOS, Windows and Linux, and those of each app on its
own system. On a branch, a change inside the folder of one app starts only the jobs of that app
(`windows/` also the general ones, as it is in the workspace). Any other change, Markdown aside, starts
them all, and so does a merge into the main branches.

## Rules

- **Originals are never touched.** Results are written to a temporary folder in the destination and
  then moved into place without overwriting anything. The core does it: a tool only writes to the
  paths given by `RunCx::temp_out`.
- **PDFs are opened only by the worker,** through `pdfapp-engine/src/open.rs`. `pdfapp-core` must not
  depend on the engine, qpdf or PDFium.
- **No network** in the app, and **no passwords** in arguments, logs, settings or error messages. A
  password is a `Secret`, which cannot be printed or serialized by accident.
- **Every text people see** is in `crates/pdfapp-core/src/texts/`, in all the languages. One that names
  something of a system has a variant with `@windows` or `@linux` after its key. The visible name of the
  app is only in `pdfapp_core::APP_NAME`.
- **Dependencies** need a permissive license. No GPL, LGPL or AGPL. The included fonts are under the
  Open Font License, an exception written in `deny.toml`.
- **What is seen is what is saved.** The shape of what a person adds to a page, and the place of each
  letter, are computed only in `pdfapp-page`. The limits of the comparisons are not to be made larger.
- **A test never takes the screen of who is working.** On the Mac the windows of the tests stay beyond the
  edge of the screens, and the program ends if one comes inside. The Linux tests have a screen without a
  monitor. What needs a real window in front, a real mouse or a real keyboard runs only on GitHub's
  machines, which are thrown away.
- **A test waits for a state, not for a time.** What takes a tenth of a second here takes ten on a busy
  machine. Where a time is what is tested, count the work of the processor, as `DeskTestCase.yardstick()`
  does in the Mac app.

## Adding or changing a tool

1. The catalogue, `pdfapp-core/src/catalog.rs`, says which files and options the tool takes. The
   command line and the apps follow it. Texts go in `texts/en.json` and `texts/it.json`; a test
   lists what is missing.
2. Write the tests in `pdfapp-engine/tests/<tool>.rs`. `common::Bench` runs a tool the way a worker
   does, and checks that the originals do not change. `pdfapp_testkit` makes the PDFs and reads the
   results. No binary files in the repository.
3. Implement `Tool` in `pdfapp-engine/src/tools/<tool>.rs`. `rotate.rs` is a complete example:
   - `cx.open(0)` opens an input, with its password, and tells the person if it is damaged;
     `cx.file(0)` is for what is not a PDF. Their errors say which input they are about; add
     `.at_input(0)` to those you find later;
   - `cx.options().text("angle")` reads an option, already checked and with its default;
   - `save::save(&pdf, &cx.temp_out("pdf"))` writes a result and keeps its protection;
   - `Produced::pages` says how many pages a result must have: they are counted in the file at the end,
     and the tool fails if one is missing;
   - `cx.notice(...)` tells the person something, `cx.progress(done, total)` how far it is;
   - a tool that draws pages sets `draws_pages` in the catalogue and reports its progress before
     the first page and after each one: a page that never ends is then given up;
   - an error is a `PdfError` with an `ErrorCode`, which has a message in every language.

A tool may panic or crash on a hostile file: only that file fails. It must not loop for ever.

### Trying it on many files

```sh
cargo xtask corpus       # downloads about 30 MB of public test PDFs into corpus/
cargo xtask corpus-test  # every tool over every file, for some minutes; fails on a crash, a hang or a wrong result
cargo xtask bench        # the speed targets, see docs/bench.md
```

The files are listed in `xtask/corpus.json`, each pinned by commit and SHA-256. They belong to their
authors and are not part of the repository. Treat them as hostile: open them only through the engine. To
add one, add its entry, with the page count from `cargo xtask corpus-test --pages`. What the program
cannot do yet with a file is a `known_limit` of its entry: the test fails when it starts working.

With [Poppler](https://poppler.freedesktop.org/) installed (`pdftoppm`), the pages written by `edit` are
also drawn by it. The tests of `edit` say when they do without; in CI `PDFAPP_POPPLER=required` makes them
fail instead.

## What the apps share

`crates/pdfapp-desk` is what a window does, without the window. The Windows and Linux apps use it as it is,
the Mac app through a bridge in `macos/ffi`. Its documentation says how: `cargo doc -p pdfapp-desk --open`.

- It knows no interface: no GTK, no Windows, no AppKit. A rule that the apps need goes there, as a reading they
  can draw. The apps draw the panel of a tool from the catalogue: a new tool or option needs no code there,
  apart from a symbol.
- It never waits on the thread of the interface, not even to ask whether a file is there: a network share
  that no longer answers can take minutes. Work for the engine goes through `Desk::slowly`, questions to the
  disk through `Desk::ask_disk`. The answer may be about something that has changed meanwhile.
- Its tests are in `tests/desk`, with a false engine and the background run by hand. Three of them do things
  in any order (`random.rs`, `editor_random.rs`, `leaving.rs`), and more of them with `PDFAPP_STRESS=6000`.
  `tests/engine.rs` has the real worker, and `tests/dying_worker.rs` stops it and changes the file under it.

## The page editor

The same rules and the same pictures on the three systems, in three layers:

| Layer | What it knows | Its guide |
|---|---|---|
| `crates/pdfapp-page` | The objects, their measures, the layout of the text, what they look like, what is under the pointer | `cargo doc -p pdfapp-page --open`: the units and the JSON format too |
| `crates/pdfapp-desk/src/editor` | What a press or a key does, undo, the zoom, what to draw again | the documentation of `pdfapp_desk::editor` |
| The canvas of each app | Passes on the pointer and the keys, and paints a list | the chapters below |

The engine writes the same list in the PDF, in `pdfapp-engine/src/edits.rs`; `pdfapp edit` reads it from a
file. The tool is in `catalog::all_tools` but not in `catalog::tools`: an app shows it with `Desk::offer_editor`.

- An outline that programs paint in different ways, such as that of a flat ellipse, is a filled shape,
  made in `outline.rs`. `Draw::Stroke` is only for what they all paint the same.
- `tests/page/saved-1.json` is a list as people have saved it: it must always be read. Do not write it
  again to make a test pass.
- The fonts have their own license and a [README](crates/pdfapp-page/fonts/README.md).

### What is already on a page

`pdfapp-engine/src/content` reads the content of a page into operations, letters, lines and images: where each
is seen, the bytes that draw it, and what a person can do with a line. It changes nothing. Its guide is
`cargo doc -p pdfapp-engine --open`.

| Part of `pdfapp-engine/src` | What it does |
|---|---|
| `content` | Reads a page |
| `changes` | Writes the changes: only the bytes that are about a changed piece take the place of others |
| `changed.rs` | For the editor: one page taken out of its document and kept in memory, with and without the changes |
| `page_tree.rs` | Puts the list of the pages in order before qpdf reads it, so that none is lost |

A change is judged before it is saved, and refused if it fails. `changes/check.rs` reads the changed page again and
wants each letter there, once, seen and in its order, and all the others as they were. `changes/sight.rs` draws the
page with PDFium and looks at the ink, to find the letters that nobody would see.

`change_lines` changes lines of real files in every way, and looks with PDFium at what came of it:

```sh
PDFAPP_PDFIUM_DIR=vendor/pdfium cargo run --release -p pdfapp-engine --example change_lines -- corpus/*.pdf
```

`ONLY=<kind>` tries one kind of change, `POPPLER=1` asks Poppler too, `KEEP=<folder>` keeps the files that are not
right, and `FAULTS=1` spoils what is right, to see that the measure notices.

After a change to it, compare its letters and images with those of PDFium on the public PDFs. It also says how long a page takes:

```sh
PDFAPP_PDFIUM_DIR=vendor/pdfium cargo run --release -p pdfapp-engine --example compare_letters -- corpus/*.pdf
```

Where PDFium does not follow the format the reader does, as Poppler: `/Font` in an `/ExtGState`, and `Tz`, `Ts`
and `TL` that a form takes from what draws it. PDFium draws those rare letters somewhere else.

`SHOW_DIFFERENCES=1` lists them one by one. PDFium answers with the code of a letter where the file does not
say its character, and cuts widths to thousandths: those differences are expected.

How letters are joined into lines is a choice, not something that a PDF says. To look at it, a JSON object for
each line of a page: `cargo run --release -p pdfapp-engine --example page_lines -- <file> <page>`.

Which images are pictures is a choice too: a PDF uses them also for lines, shadows and shades. The rules are in
`content/pictures.rs`, and how a picture is changed in `changes/picture.rs`. To look at both on a real file,
`cargo run --release -p pdfapp-engine --example change_picture -- <file> <page>` lists the pictures of a page,
and with a change writes a copy of the document.

### Comparing what is seen with what is saved

Each app has a test that takes the pixels of its window and compares them with the saved file, drawn by the
engine alone. Each has also been broken on purpose, to see that it notices. After a change to what is painted,
run the one of every app you touched, and look at the pictures.

| Where | How | Pictures |
|---|---|---|
| The shapes alone, without an app | `PDFAPP_PAGE_PICTURES=<folder> cargo test -p pdfapp-page` | in that folder |
| Mac | `swift test --filter PixelTests`, as [below](#the-mac-app) | with `PDFAPP_EDITOR_PICTURES=<folder>` |
| Linux | `linux/tools/container.sh ui.sh part pixels`; again with `PDFAPP_RENDERER=gl` before it, which is how a graphics card paints | `linux/shots` |
| Windows | in CI, with the other tests of the desktop | the artifacts `windows-app-*` |

Without an app at all: `cargo run -p pdfapp-desk --example editor` plays a session with the real worker and
checks the saved file. `PDFAPP_STRESS=100000 cargo test --release -p pdfapp-page --test page slow_model`
compares writing with a slow model of it, on random actions. The measures of speed are in
[docs/bench.md](docs/bench.md#the-page-editor).

Two variables help with the tests of the apps. `PDFAPP_PAGE_SECONDS` says, in debug builds only, how long a page can
take before it is given up, so that a test does not wait a minute. `PDFAPP_SESSION=<scale>-<seed>`, such as
`100-1589`, plays again one random session of the Windows tests with a window: each session tells its number.

## The Mac app

It has its own Rust workspace, `macos/ffi`, and a Swift package, `macos`. You need macOS 14 or
later and Xcode.

```sh
macos/build.sh debug        # first: it builds the app and makes the Swift code of the bridge
(cd macos && PDFAPP_WORKER="$PWD/build/pdfapp.app/Contents/MacOS/pdfapp-worker" swift test)
(cd macos/ffi && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test)
(cd macos/ffi && cargo deny check licenses)
```

After a release build, which has the fonts in a folder, `swift test` also needs
`PDFAPP_FONTS_DIR="$PWD/build/pdfapp.app/Contents/Resources/Fonts"`.

- **No window, no icon in the Dock and no menu is shown** by `swift test`, the rehearsal and the measures: see
  `Unseen.swift`. You can go on working. What needs a window in front is in `RealInputTests`, only for
  GitHub's machines. `PDFAPP_SEEN=1` shows the windows: use it for the figures of `docs/bench.md`, because a
  window out of sight costs less, and only when nobody is using the computer.
- The bridge gives Swift the same desk, with the same names: a new reading or command needs a method in
  `src/desk.rs`, and what it gives a record in `src/records.rs`. The desk stays on the main thread; used from
  another, or from inside one of its own calls, it stops the app.
- `Model/Workspace.swift` is one desk and the views that draw it. A command goes through `act`, which then tells
  the views what changed. A reading is asked of `desk` whenever it is needed: no copy is kept.
- Swift keeps what only a Mac does: photos in HEIC, folders and names as Finder shows them, the width of the
  pages in the settings of the system.
- There is no false engine in Swift, because the bridge would carry it into the app: what a desk does is tested
  in Rust. The tests here have the real worker, with the background done by hand (`DeskTestCase`).
- The canvas is in `Editor/`. `CanvasView` asks for a frame after each change; only numbers cross the bridge
  (`macos/ffi/src/canvas`), and `Painter` asks once for what each stands for.
  - The page, the objects and what the annotations tint are painted together by Core Graphics in sRGB, on
    squares of 512 pixels that the graphics card moves. In layers of their own, Core Animation would mix a
    highlight with the page in the colors of the screen, which are not those of the file. Only what the editor
    says has changed is painted again.
  - A text can be very long: what is done after each letter does not ask for all of it, nor for all the objects.
  - `CanvasWriting.swift`: the input methods of the system give the letters; the text, its caret and its lines
    are of the editor.
- What was already in a document is tried on small ones made by `DocumentCase`. For real ones, in the window:
  `PDFAPP_CORPUS=<folder> swift test --filter RealDocumentTests`, with `PDFAPP_CORPUS_PART=2/10` for a part of them.
- A page can have thousands of lines. `SpokenPages`, which tells them to screen readers, makes nothing until somebody
  asks, and a movement of the pages does not make it again.
- For a picture of a state without clicking, in a debug build (the steps are in `Rehearsal.swift`):
  `macos/build/pdfapp.app/Contents/MacOS/pdfapp --rehearse dark add=file.pdf tool=rotate wait=1 picture=/tmp/a.png quit`

## The Linux app

It is in `linux`, with its own Rust workspace, so that only those who work on it need GTK. It is built
and tested on Fedora 45, which has the GTK and libadwaita it is written for. On another system, a Mac
too, the same commands run in a container: it needs Docker and about 5 GB.

```sh
linux/tools/container.sh                    # everything CI does, in the container
linux/tools/container.sh check.sh build ui  # some steps: build, lint, test, ui, release
linux/tools/container.sh ui.sh test_window.py                 # the UI tests of one file
linux/tools/container.sh ui.sh part editor  # one of the three parts that CI runs apart: app, editor, pixels
linux/tools/container.sh ui.sh shot --lang it --scheme dark --scale 2 --size 720x540
linux/tools/container.sh ui.sh gallery      # a picture of every screen
(cd linux && cargo deny check licenses)     # this one needs no GTK
```

On Fedora, install the packages of `linux/tools/packages.txt` and call `linux/tools/check.sh` and
`linux/tools/ui.sh` directly. Pictures of the window and what the app printed are left in `linux/shots`:
look at them.

- The window draws what `pdfapp-desk` says and passes on what the person does. `src/main.rs` lists the
  modules; what can be checked without a screen is in the library, `src/lib.rs`. An action with its keys is
  a line in `src/commands.rs`. GTK and libadwaita are LGPL: they stay libraries of the system.
- While GTK is filling an element of a grid, do not touch the widget around it: it is not owned yet, and
  taking it frees it.
- The canvas is in `src/editor.rs` and `src/editor`. Its pages are nodes of GSK, in pixels of the screen, kept
  for as long as they do not change: `painting.rs` says why. A texture never has a filter of its own there:
  without a graphics card GTK would blur it on a screen at 200%.
- What is on the pages is told to a screen reader by `src/editor/elements.rs`. A page can have thousands of lines, and
  an element costs GTK up to half a millisecond: only those in sight have one, made a few at a time when the pages rest.
- The UI tests are in `linux/tests/ui`. They run the app on a screen without a monitor (Xvfb) and drive it
  through its accessibility tree (`linux/tools/uitest.py`): find by role and name, press, read, wait with a
  deadline. No coordinates and no fixed waits. A warning from GTK or libadwaita fails them.
  `linux/examples/papers.rs` makes and reads the documents, and `false_desktop.py` stands for the file
  manager and the portals.
- The build puts the worker and PDFium beside the app; `PDFAPP_WORKER` names another worker.

### The Flatpak

`linux/flatpak` has the manifest of the package, for x86_64 and ARM64 on the GNOME runtime. CI builds,
installs and tests it. The [README](README.md#linux) says how to install and build it, and what the sandbox
keeps to itself. To try it on a file, and to remove it:

```sh
flatpak run --file-forwarding io.github.franz_89.Pdfapp @@ some.pdf @@
flatpak uninstall --user io.github.franz_89.Pdfapp
```

- The build has no network. After a change to either `Cargo.lock`, run
  `linux/flatpak/cargo-sources.py`: CI fails when `cargo-sources.json` does not match them.
- PDFium is the one of `cargo xtask fetch-pdfium`: a new version changes the manifest too, and a test
  says so. Another test says which files still hold an old name or identifier of the app.
- The permissions are in the manifest, each with its reason.
- `linux/tools/flatpak-test.sh BUNDLE` drives an installed bundle with the real portals. It writes in the
  home: use a throwaway machine, with xdg-desktop-portal 1.19 or later.

## The Windows app

`windows/` is part of the workspace. On the other systems it builds an empty program, and the tests
of its layout run there too.

```sh
cargo test -p pdfapp-windows                                # everywhere
cargo build -p pdfapp-worker                                # the engine for the next one
cargo test -p pdfapp-windows --test desktop -- --ignored    # on Windows: uses the real app
```

**The last command needs a desktop that nobody is using**: it types, moves the mouse, and changes the theme,
the size of the texts and the scale of the screen, then puts them back. It leaves pictures of every
screen in `target/tmp/windows-app`; in CI they are the artifacts `windows-app-*`. Look at them.

A test can look at the window in two ways. `App::client` and `App::shot` ask the window for a picture, and it
draws itself again to give it: right for how something looks, but a part that had stayed old is new by then. To
know what the app really has on the screen use `App::on_screen`, which copies the screen: the window must be in
front, whole, with nothing over it.

- What a window shows is a tree of `Node`s that the app builds again after every event. Everything that
  can be read or used has a name and an id, which is also how the tests find it.
- `src/home/` is the app itself, on top of `pdfapp-desk`, and `src/ui/` arranges the tree, moves the focus,
  selects and scrolls. Both are without Windows, and their tests run everywhere: put the logic there. An
  action with its keys is a line in `src/home/commands.rs`.
- `src/desktop/` draws, talks to Windows and to UI Automation. Nothing there may stay borrowed during a call
  that sends messages.
- `App::view` and `App::handle` run on the thread that draws: they never wait. What opens a dialog or a
  menu, or talks to another program, is a `Task` that the window does afterwards. Other threads talk to the
  window through its `Inbox`.
- Who cannot see the window must miss nothing. The constructors of `Node` ask for a name; their documentation
  says what else to tell, and `Task::Say` and `Task::Mention` are for what happens without a text. After
  changing a screen read `spoken-en.txt` and `spoken-it.txt`, among the pictures: they are what a screen
  reader is given while the whole app is used with the keyboard. On x64 Axe.Windows looks at every screen
  too, and a fault fails the test.
- The canvas is in `src/home/editor/`, and its large pages are a `Node::board`. While something moves only
  the board is drawn again, and what is around it follows a moment later (`App::has_only_board_news`).
- Many things of the same size go in a `Node::grid`: the app gives only their keys, and `App::cell` makes
  one when it can be seen.
- `pdfapp-desktop --gallery`, in a debug build, shows every element in every state, and `--gallery-grid` a
  grid of thousands. Add new elements there. `--lang it` chooses the language.
- The icon is drawn by `python3 windows/tools/icon.py`: run it after changing it, and commit the result.

### Checking the Windows code from a Mac

The part that is only for Windows can be checked, not run, from another system. Some dependencies
compile C++ while they are checked, so give them a script that stands in for the compiler and the
archiver:

```sh
rustup target add x86_64-pc-windows-msvc
mkdir -p target
cat > target/fake-cc.sh <<'EOF'
#!/bin/sh
# Stands in for the C compiler and the archiver: it only creates the file it is asked for.
prev=
for a in "$@"; do
  case $a in -Fo*) : > "${a#-Fo}" ;; -out:*) : > "${a#-out:}" ;; esac
  [ "$prev" = -o ] && : > "$a"
  prev=$a
done
exit 0
EOF
chmod +x target/fake-cc.sh
fake="$PWD/target/fake-cc.sh"
CC_x86_64_pc_windows_msvc="$fake" CXX_x86_64_pc_windows_msvc="$fake" AR_x86_64_pc_windows_msvc="$fake" \
    cargo clippy -p pdfapp-windows --all-targets --target x86_64-pc-windows-msvc -- -D warnings
```

## Packages and licenses

| Package | Made by | Workflow |
|---|---|---|
| Mac `.dmg` | `macos/build.sh` | CI |
| Flatpak | `flatpak-builder`, see [The Flatpak](#the-flatpak) | Flatpak |
| Windows installer and zip | `cargo xtask windows-package`, on Windows | Windows packages |
| Command line alone | `cargo xtask cli-archive` | Command line archives |

The last three workflows run only when a change touches what goes into their package, and on demand
with "Run workflow".

- After adding or updating a dependency, run `cargo xtask licenses` (it needs Python 3): it collects
  the license texts to give out with the command line, and stops when one is missing.
- `python3 xtask/cli_smoke.py <unpacked folder>` tries a command line archive.
- The Windows packages need [Inno Setup](https://jrsoftware.org/isdl.php) 6 (name its `ISCC.exe` in `ISCC`
  when it is not in the usual place). The installer is `windows/installer/setup.iss`; names, version and
  texts are written around it by `xtask/src/windows_package.rs`. The command line is alone in `bin`, the
  only folder put on the `PATH`, and finds the worker in the folder above.
- `windows/installer/test-packages.ps1` installs, uses and removes the packages: it changes the `PATH` and
  the registry, so it runs only in the "Windows packages" workflow.
