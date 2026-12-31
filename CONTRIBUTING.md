# Contributing

By contributing you agree to release your work under the [0BSD](LICENSE) license, like the rest
of the project.

## Where things are

| To change | Look in | Read below |
|---|---|---|
| What a tool does | `crates/pdfapp-engine/src/tools` | [Adding or changing a tool](#adding-or-changing-a-tool) |
| Its options, its texts | `crates/pdfapp-core` | the same |
| The command line | `crates/pdfapp-cli` | |
| Objects added to a page: text, shapes, how they look | `crates/pdfapp-page` | [What is added to a page](#what-is-added-to-a-page) |
| What the apps do, whatever the system | `crates/pdfapp-desk` | [What the apps share](#what-the-apps-share) |
| The Mac app | `macos` | [The Mac app](#the-mac-app) |
| The Linux app | `linux` | [The Linux app](#the-linux-app) |
| The Windows app | `windows` | [The Windows app](#the-windows-app) |

The [README](README.md#how-it-is-made) shows how these fit together.

## Setup

You need [Rust](https://rustup.rs/) (the version is pinned in `rust-toolchain.toml`), a C++
compiler and Python 3. The license check also needs `cargo install cargo-deny --locked`.

```sh
git config core.hooksPath .githooks   # once per clone: refuses commits with unformatted Rust
cargo xtask fetch-pdfium              # once per clone or worktree: PDFium, in vendor/pdfium
```

To use a PDFium that is somewhere else, set `PDFAPP_PDFIUM_DIR` to its folder.

## Checks

A pull request needs these to pass. They run from the root of the repository.

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace                # or: cargo nextest run --workspace
cargo deny check licenses
```

Run the tests of the whole workspace: those of the command line need the worker, which is another
package, and an old one gives confusing results. To see what the workers print, set
`PDFAPP_WORKER_STDERR=1`. With `CARGO_TARGET_DIR` out of the repository, as in the container of
the Linux app, set `PDFAPP_PDFIUM_DIR` to `vendor/pdfium` too: the worker looks for it beside
`target`.

CI (`.github/workflows/ci.yml`) runs the checks on macOS, Windows and Linux, and those of each app
on its own system. On a branch, a change inside `macos/`, `linux/` or `windows/` starts only the
jobs of that app (`windows/` also the general ones, as it is in the workspace). A change to anything
else, Markdown aside, starts them all, and so does a merge into the main branches.

## Rules

- **Originals are never touched.** Results are written to a temporary folder in the destination and
  then moved into place without overwriting anything. The core does it: a tool only writes to the
  paths given by `RunCx::temp_out`.
- **PDFs are opened only by the worker,** through `pdfapp-engine/src/open.rs`. `pdfapp-core` must not
  depend on the engine, qpdf or PDFium.
- **No network** in the app, and **no passwords** in arguments, logs, settings or error messages. A
  password is a `Secret`, which cannot be printed or serialized by accident.
- **Every text people see** is in `crates/pdfapp-core/src/texts/`, in all the languages.
- **Dependencies** need a permissive license. No GPL, LGPL or AGPL. The included fonts are under the
  Open Font License, an exception written in `deny.toml`.
- The visible name of the app is only in `pdfapp_core::APP_NAME`.

## Adding or changing a tool

1. The catalogue, `pdfapp-core/src/catalog.rs`, says which files and options the tool takes. The
   command line and the apps follow it. Texts go in `texts/en.json` and `texts/it.json`; a test
   lists what is missing.
2. Write the tests in `pdfapp-engine/tests/<tool>.rs`. `common::Bench` runs a tool the way a worker
   does, and checks that the originals do not change. `pdfapp_testkit` makes the PDFs and reads the
   results. No binary files in the repository.
3. Implement `Tool` in `pdfapp-engine/src/tools/<tool>.rs`. `rotate.rs` is a complete example:
   - `cx.open(0)` opens an input, with its password, and tells the person if it is damaged. Do not
     use `open::pdf` for that. `cx.file(0)` is for what is not a PDF. Their errors say which input
     they are about; add `.at_input(0)` to those you find later;
   - `cx.options().text("angle")` reads an option, already checked and with its default;
   - `save::save(&pdf, &cx.temp_out("pdf"))` writes a result and keeps its protection;
   - `cx.notice(...)` tells the person something, `cx.progress(done, total)` how far it is;
   - a tool that draws pages sets `draws_pages` in the catalogue and reports its progress before
     the first page and after each one: a page that never ends is then given up;
   - an error is a `PdfError` with an `ErrorCode`, which has a message in every language.

A tool may panic or crash on a hostile file: only that file fails. It must not loop for ever.

## What is added to a page

`crates/pdfapp-page` holds what a person adds to a page (text, images, highlights, shapes, drawings,
signatures): their measures, the layout of the text, what they look like, what is under the pointer.
The documentation of the crate (`cargo doc -p pdfapp-page --open`) has the units and the JSON format.

`pdfapp edit` reads the objects from a file and the engine writes them, in `pdfapp-engine/src/edits.rs`.
The tool `edit` is in `catalog::all_tools` but not in `catalog::tools`: an app shows it when it has a canvas, with
`Desk::offer_editor`.

- **What is seen is what is saved.** The apps paint the list that `draw` gives and the engine writes the
  same list. Do not compute a shape or the place of a letter anywhere else.
- An outline that programs paint in different ways, such as that of a flat ellipse, is computed in
  `outline.rs` as a filled shape. `Draw::Stroke` is only for what they all paint the same.
- `tests/page/saved-1.json` is a list as people have saved it: it must always be read. Do not write it
  again to make a test pass.
- After a change to how something looks, look at it:
  `PDFAPP_PAGE_PICTURES=<folder> cargo test -p pdfapp-page` saves the pictures of the tests there.
- `tests/page/typing_model.rs` compares writing with a slow model of it, on random actions. After a change to `typing.rs` play
  more of them: `PDFAPP_STRESS=100000 cargo test --release -p pdfapp-page --test page slow_model`.
- `cargo run --release -p pdfapp-page --example speed` measures the work of every frame: see
  [docs/bench.md](docs/bench.md).
- The fonts are in `fonts/`, with their own license and a [README](crates/pdfapp-page/fonts/README.md).

## What the apps share

`crates/pdfapp-desk` is what a window does, without the window. The Windows and Linux apps use it as it is;
the Mac app through a bridge, in `macos/ffi`. The documentation of the crate says how an app uses it:
`cargo doc -p pdfapp-desk --open`.

- It knows no interface: no GTK, no Windows, no AppKit. A rule that the apps need goes there, as a reading they
  can draw.
- It never waits on the thread of the interface, not even to ask whether a file is there. Work for the
  engine goes through `Desk::slowly`, and questions to the disk through `Desk::ask_disk`, which has threads
  of its own: a network share that no longer answers can take minutes. The answer may be about something
  that has changed meanwhile.
- The editor of the pages is in `src/editor`: its documentation is the guide for the canvas of the apps. An app
  passes on the pointer and the keys and paints a list; a rule about what a press or a key does goes here. While
  something is dragged the document does not change: see `acting.rs`. `cargo run -p pdfapp-desk --example editor`
  plays a session with the real worker, and `cargo run --release -p pdfapp-desk --example editor_speed` measures
  the work of every frame.
- Its tests are in `tests/desk`, with a false engine and the background run by hand: no waiting.
  `random.rs`, `editor_random.rs` and `leaving.rs` do things in any order; `PDFAPP_STRESS=6000` makes it do more. `tests/engine.rs` has the real worker,
  and `tests/dying_worker.rs` stops it and changes the file under it.
- A text that names something of one system has a variant with `@windows` or `@linux` after its key.

## The Mac app

It has its own Rust workspace, `macos/ffi`, and a Swift package, `macos`. You need macOS 14 or
later and Xcode.

```sh
macos/build.sh debug        # first: it builds the app and makes the Swift code of the bridge
(cd macos && PDFAPP_WORKER="$PWD/build/pdfapp.app/Contents/MacOS/pdfapp-worker" swift test)
# After a release build, which has the fonts in a folder, the tests need its place too:
# PDFAPP_FONTS_DIR="$PWD/build/pdfapp.app/Contents/Resources/Fonts"
(cd macos/ffi && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test)
(cd macos/ffi && cargo deny check licenses)
```

- What a window does is in `pdfapp-desk`: a rule never goes in Swift. `macos/ffi` gives Swift the same desk, with
  the same names: a new reading or command needs a method in `src/desk.rs`, and what it gives a record in
  `src/records.rs`.
- The desk stays on the main thread. Used on another, or from inside one of its own calls, it stops the app.
- `Model/Workspace.swift` is one desk and the views that draw it. A command goes through `act`, which then tells
  the views what changed; a reading is asked of `desk` whenever it is needed, and no copy is kept.
- `Model/Pictures.swift` has the pictures in sight. Their pixels are those of the desk, not a copy: see `Picture`
  in `Model/Bridge.swift`.
- Swift keeps what only a Mac does: photos in HEIC (`Model/Photos.swift`), folders as Finder shows them, names as
  Finder shows them, the width of the pages in the settings of the system.
- The tests of the app have the real worker, with the background done by hand: see `DeskTestCase`. There is no false
  engine in Swift, because the bridge would carry it into the app. What a desk does is tested in Rust.
- The panel of a tool is drawn from the catalogue: a new tool or option needs no Swift code, apart from
  a symbol in `Model/Catalogue.swift`.
- The command line is in `Contents/Helpers` of the bundle, with the worker of the app.
  `Model/CommandLineTool.swift` links it and `Views/CommandLineSheet.swift` says what happened.
- The pages one by one are in `Pages/`.
- The editor of the pages is in `Editor/`, and its rules in `pdfapp_desk::editor`, whose documentation is the guide.
  `CanvasView` asks for a frame after each change and passes on the pointer and the keys; its commands go through
  `Workspace.edit`. Only numbers cross the bridge at every frame (`macos/ffi/src/canvas`): `Painter` asks once for
  what each stands for, and keeps it.
  - The page, the objects, what the annotations tint and what is above them are painted together, by Core Graphics in
    sRGB, on squares of 512 pixels that the graphics card then moves. Not in layers of their own: Core Animation would
    mix a highlight with the page in the colours of the screen, which are not those of the file. A square is painted
    again only when what is on it is different, and only where the editor says that something changed: the rest is copied
    from the square on the screen.
  - `EditorPixelTests` compares what the app paints with the saved file as the engine draws it. The tolerance is for
    the soft edges and is not to be made larger. `PDFAPP_EDITOR_PICTURES=<folder>` saves both pictures.
  - Writing is in `CanvasWriting.swift`: the input methods of the system give the letters, and the text, its caret and its
    lines are of the editor. After every command `Workspace.onTold` looks whether an input method is to be told to finish.
    A text can be very long: what is done after each letter does not ask for all of it, nor for all the objects.
  - The paper is white in every theme: what is painted on it takes the colours of the light one.
  - The sheet where a person signs is `SigningSheet.swift`; what they draw on it is a `Signing` of the editor.
- Nothing that waits runs on the main thread.
- A debug build can be brought to a state without clicking, for a screenshot. The steps are in
  `Rehearsal.swift`:
  `macos/build/pdfapp.app/Contents/MacOS/pdfapp --rehearse dark add=file.pdf tool=rotate wait=1 picture=/tmp/a.png quit`
- `swift test`, the rehearsal and the measures never show a window, an icon in the Dock or a menu, and never take the
  keyboard: see `Unseen.swift`. You can go on working. The windows are real, beyond the edge of the screens.
  A thread ends the program if one of its windows comes inside a screen, or if it becomes the program in front. What needs
  a window in front, such as a real click on a list, is in `RealInputTests`, which runs only on GitHub's machines.
  `PDFAPP_SEEN=1` shows them. The figures of a measure for `docs/bench.md` need it, because a window out of sight costs
  less: run them when nobody is using the computer.
- `PDFAPP_MEASURE_LAUNCH=1` prints the milliseconds from the start to a window that answers.
  `PDFAPP_MEASURE_PAGES=file.pdf` prints how long its pages take to be drawn and to scroll, and
  `PDFAPP_MEASURE_EDITOR=file.pdf` how long they take in the editor, with a large object dragged over them;
  with `PDFAPP_MEASURE_LINES=1` too, only long lines by hand, long texts and the paper of the signature.
- A test with a limit of time counts the work of the processor and compares it with `DeskTestCase.yardstick()`: the time on
  the clock is also that of the other programs, and a busy computer would make the test fail.

## The Linux app

It is in `linux`, with its own Rust workspace, so that only those who work on it need GTK. It is built
and tested on Fedora 45, which has the GTK and libadwaita it is written for. On another system, a Mac
too, the same commands run in a container: it needs Docker and about 5 GB.

```sh
linux/tools/container.sh                    # everything CI does, in the container
linux/tools/container.sh check.sh build ui  # some steps: build, lint, test, ui, release
linux/tools/container.sh ui.sh shot --lang it --scheme dark --scale 2 --size 720x540
(cd linux && cargo deny check licenses)     # this one needs no GTK
```

On Fedora, install the packages of `linux/tools/packages.txt` and call `linux/tools/check.sh` and
`linux/tools/ui.sh` directly.

- The window draws what `pdfapp-desk` says and passes on what the person does: a rule never goes in
  the window. `src/main.rs` lists the modules. What can be checked without a screen, such as the size
  of the sheets and the paths of the portal, is in the library, `src/lib.rs`.
- The options are drawn from the catalogue: a new tool needs only an icon, in `src/icons.rs`. Those
  the platform does not have are in `data`.
- An action with its keys is a line in `src/commands.rs`: the menus and the window of the shortcuts
  follow it.
- The pages one by one are in `src/pages.rs` and `src/pages`. The grid holds places and not pages: a
  change to the pages never moves its elements, each shows another page. While GTK is filling an
  element, do not touch the widget around it: it is not owned yet, and taking it frees it.
- The editor of the pages is in `src/editor.rs` and `src/editor`. Its pages are nodes of GSK, made in
  pixels of the screen and kept for as long as they do not change: `painting.rs` says why. A texture never
  has a filter of its own there: without a graphics card GTK would blur it on a screen at 200%.
- The UI tests are in `linux/tests/ui`. They run the app on a screen without a monitor (Xvfb) and
  drive it through its accessibility tree (`linux/tools/uitest.py`): find by role and name, press,
  read, wait with a deadline. No coordinates and no fixed waits. A warning from GTK or libadwaita
  fails them. `ui.sh test_window.py` runs one file. The documents they use are made and read by
  `linux/examples/papers.rs`, and `false_desktop.py` stands for the file manager and the portals of
  Flatpak.
- `test_editor_pixels.py` compares what is seen in the editor with the saved file: the pixels of the window
  with one picture of the page that the worker draws. Its two limits are not to be made larger. Everything
  that paints is to be tried in the way of a graphics card too, which here the processor stands for:
  `PDFAPP_RENDERER=gl linux/tools/container.sh ui.sh test_editor_pixels.py`.
- `ui.sh gallery` takes a picture of every screen, in the language, colors and sizes asked.
- Pictures of the window and what the app printed are left in `linux/shots`. Look at them.
- The build puts `pdfapp-worker` and PDFium beside the app, where a package has them.
  `PDFAPP_WORKER` names another worker.
- `PDFAPP_MEASURE_LAUNCH=1` prints the milliseconds from the start to the first frame, and quits.
- `linux/tools/container.sh check.sh release` prints it, and `check.sh first_page` how long until the
  first page of a document given to the window is on the screen, five times, with the memory of the app
  and its workers with 0, 1 and 300 files (`PDFAPP_MEASURE_FIRST_PAGE`).
- `linux/tools/container.sh check.sh release scroll` prints how long the frames take while a long
  document scrolls page by page, and how long it takes to move a thousand of its pages.
- `linux/tools/ui.sh editor [WIDTH HEIGHT SCALE]`, with the app built in release, prints how soon a page is
  seen in the editor, and how long the frames take while something is dragged, zoomed and scrolled
  (`PDFAPP_MEASURE_EDITOR`).
- GTK and libadwaita are LGPL: they stay libraries of the system, never copied into the program.

### The Flatpak

`linux/flatpak` has the manifest of the package, for x86_64 and ARM64 on the GNOME runtime. CI builds
it (`.github/workflows/flatpak.yml`), installs it and tests it; the bundles are the artifacts
`flatpak-x86_64` and `flatpak-aarch64` of the run. The [README](README.md#linux) says how to
install a bundle, how to build the package on your own Linux, and what the sandbox keeps to itself.
To try the installed package on a file, and to remove it:

```sh
flatpak run --file-forwarding io.github.franz_89.Pdfapp @@ some.pdf @@
flatpak uninstall --user io.github.franz_89.Pdfapp
```

- The build has no network. After a change to either `Cargo.lock`, run
  `linux/flatpak/cargo-sources.py`: CI fails when `cargo-sources.json` does not match them.
- PDFium is the one of `cargo xtask fetch-pdfium`: a new version changes the manifest too, and a test
  says so. Another test says which files still hold an old name or identifier of the app.
- The permissions are in the manifest, each with its reason. There is no network.
- `linux/tools/flatpak-test.sh BUNDLE` installs a bundle and drives it with the real portals
  (`linux/tests/flatpak`). It writes in the home and installs the app: use a throwaway machine. It
  needs a document portal that can tell where a file really is (xdg-desktop-portal 1.19 or later);
  with an older one the app asks where to save the results of a file the portal hands over.

## The Windows app

`windows/` is part of the workspace. On the other systems it builds an empty program, and the tests
of its layout run there too.

```sh
cargo test -p pdfapp-windows                                # everywhere
cargo build -p pdfapp-worker                                # the engine for the next one
cargo test -p pdfapp-windows --test desktop -- --ignored    # on Windows: uses the real app
```

The last command needs a desktop that nobody is using: it types, moves the mouse, and changes the
theme, the size of the texts and the scale of the screen, then puts them back. It leaves pictures of
every screen in `target/tmp/windows-app`; in CI they are the artifacts `windows-app-*`. Look at them.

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

### How it is written

- What a window shows is a tree of `Node`s that the app builds again after every event. Everything that
  can be read or used has a name and an id, which is also how the tests find it. Texts and passwords are
  typed in fields of Windows, the rest is drawn by us.
- Who cannot see the window must miss nothing. The constructors of `Node` ask for a name; then `heading`
  for a title, `help` for what is written beside a control, `wrong` for a field to correct, `keys` for the
  keys of a command, `silent` for what is already said with something else, `told` for a text that must be
  heard when it appears. What happens without a text is a `Task::Say`, at once, or a `Task::Mention`, after
  the rest.
- The tests leave in `spoken-en.txt` and `spoken-it.txt`, among the pictures, what a screen reader says
  while the whole app is used with the keyboard. Read them after changing a screen. They come from the
  events and the properties of UI Automation, not from Narrator.
- On x64 the tests also look at every screen with Axe.Windows, which `tools/axe-windows.ps1` downloads and
  checks. A fault fails the test, and is in `axe.txt`.
- `src/home/` is the app itself, on top of `pdfapp-desk` and without Windows: its tests run everywhere,
  with a false engine. A new tool or option needs no code there, apart from a symbol in `src/ui/icons.rs`.
  An action with its keys is a line in `src/home/commands.rs`.
- `src/ui/` arranges the tree, moves the focus, selects and scrolls, without Windows either: put the
  logic there, with its tests. `src/desktop/` draws, talks to Windows and to UI Automation. Nothing there
  may stay borrowed during a call that sends messages.
- `App::view` and `App::handle` run on the thread that draws: they never wait. What opens a dialog or a
  menu, or talks to another program, is a `Task` that the window does afterwards. Other threads talk to the
  window through its `Inbox`.
- Many things of the same size go in a `Node::grid`. The app gives only their keys, and `App::cell` makes
  one when it can be seen; assistive programs find all of them. The app also keeps which are selected.
  The files are as large as they can be, the single pages as wide as the person wants: `Sheets` says which.
- The pages one by one are in `src/home/pages.rs`. How many are in a row, and where something would be
  dropped, is in `pdfapp-desk`, the same for every app.
- The document being edited is in `src/home/editor/`, and its large pages are a `Node::board`. What is on
  them and what the pointer and the keys do there comes from `pdfapp_desk::editor`: read its guide first.
  While something moves only the board is drawn again, and what is around it follows a moment later:
  `App::has_only_board_news` says when. What is beside the board is `shy`: the mouse uses it and leaves the
  keyboard on the pages.
- The icon is drawn by `python3 windows/tools/icon.py`: run it after changing it, and commit the result.
- `pdfapp-desktop --gallery`, in a debug build, shows every element in every state, and `--gallery-grid` a
  grid of thousands. Add new elements there.
- `--lang it` chooses the language, `PDFAPP_WORKER` another worker than the one beside the program.
- `PDFAPP_MEASURE_LAUNCH=1` measures the time to the first drawing and quits. It writes to the file in
  `PDFAPP_MEASURE_LAUNCH_FILE`, or to the standard error.
- `PDFAPP_MEASURE_FIRST_PAGE=folder` tells how long until the first page of `first.pdf` is on the screen,
  and the memory with 0, 1 and 300 files, in `PDFAPP_MEASURE_FIRST_PAGE_FILE` or on the standard error.
  The test `a_thousand_pages_to_measure` leaves the folder in `target/tmp/measure`.
- `PDFAPP_MEASURE_EDITOR=1` edits the document it is given: how long until its page is on the screen,
  the frames while something is dragged and while it scrolls, how soon a larger page is sharp, a movement
  in lines of up to 20,000 points, a letter in a text of 99,000, and how long two large pasted images
  take. It writes them in `PDFAPP_MEASURE_EDITOR_FILE` or to the standard error.
- `PDFAPP_MEASURE_PAGES=1` puts together the document it is given, scrolls over a thousand pages, and writes
  how long the frames took, in `PDFAPP_MEASURE_PAGES_FILE` or to the standard error. CI does it after every
  release build, on a computer without a graphics card.

### The Windows packages

On Windows, with [Inno Setup](https://jrsoftware.org/isdl.php) 6 (name its `ISCC.exe` in `ISCC` when
it is not in the usual place) and Python 3:

```sh
cargo xtask windows-package    # the installer and the zip for this processor, in target/dist
```

The installer is `windows/installer/setup.iss`; names, version and texts are written around it by
`xtask/src/windows_package.rs`, from `pdfapp_core::APP_NAME`, `windows/src/identity.rs` and the text
files. The command line is alone in `bin`, the only folder put on the `PATH`; it finds the worker in
the folder above. Packaging also fails if a program needs a runtime that Windows may not have.

`windows/installer/test-packages.ps1` installs, uses and removes the packages: it changes the `PATH`
and the registry, so it runs in the "Windows packages" workflow, on machines that are thrown away.

## Packages and licenses

| Package | Made by | Workflow |
|---|---|---|
| Mac `.dmg` | `macos/build.sh` | CI |
| Flatpak | `flatpak-builder`, see [The Flatpak](#the-flatpak) | Flatpak |
| Windows installer and zip | `cargo xtask windows-package` | Windows packages |
| Command line alone | `cargo xtask cli-archive` | Command line archives |

The last three workflows run only when a change touches what goes into their package, and on demand
with "Run workflow".

After adding or updating a dependency, run `cargo xtask licenses` (it needs Python 3): it collects
the license texts to give out with the command line, and stops when one is missing.

To try a command line archive, `python3 xtask/cli_smoke.py <unpacked folder>` uses it. Its
workflow makes and tries one for every system.

## Test corpus and speed

```sh
cargo xtask corpus       # downloads about 30 MB of public test PDFs into corpus/
cargo xtask corpus-test  # every tool over every file, for some minutes; fails on a crash, a hang or a wrong result
cargo xtask bench        # the speed targets, see docs/bench.md
```

The files are listed in `xtask/corpus.json`, each pinned by commit and SHA-256; they belong to
their authors and are not part of the repository. To add one, add its entry and take the page count
from `cargo xtask corpus-test --pages`. Treat them as hostile: open them only through the engine.

With [Poppler](https://poppler.freedesktop.org/) installed (`pdftoppm`), the pages written by `edit` are
also drawn by it: outside what was added, not one pixel may change for either program. The tests of
`edit` use it too, and say when they do without. In CI the Linux job has it: there
`PDFAPP_POPPLER=required` makes them fail instead.

Something the program cannot do yet with a file is written in its entry as a `known_limit`, with
the error codes it shows as: the file is still tried, and the test fails when it starts working or
fails in another way.
