# Contributing

By contributing you agree to release your work under the [0BSD](LICENSE) license, like the rest
of the project.

## Setup

```sh
git config core.hooksPath .githooks   # once per clone: refuses commits with unformatted Rust
cargo xtask fetch-pdfium              # once per clone or worktree: PDFium, in vendor/pdfium
```

To use a PDFium that is somewhere else, set `PDFAPP_PDFIUM_DIR` to its folder.

## Checks

CI runs these on macOS, Windows and Linux. A pull request needs all of them.

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace                # or: cargo nextest run --workspace
cargo deny check licenses
```

Run the tests of the whole workspace: those of the command line need the worker, which is another
package, and an old one gives confusing results. To see what the workers print, set
`PDFAPP_WORKER_STDERR=1`.

## Test corpus and speed

```sh
cargo xtask corpus       # downloads about 30 MB of public test PDFs into corpus/
cargo xtask corpus-test  # every tool over every file; fails on a crash, a hang or a wrong result
cargo xtask bench        # the speed targets, see docs/bench.md
```

The files are listed in `xtask/corpus.json`, each pinned by commit and SHA-256; they belong to
their authors and are not part of the repository. To add one, add its entry and take the page count
from `cargo xtask corpus-test --pages`. Treat them as hostile: open them only through the engine.

## Rules

- **Originals are never touched.** Results are written to a temporary folder in the destination and
  then moved into place without overwriting anything. The core does it: a tool only writes to the
  paths given by `RunCx::temp_out`.
- **PDFs are opened only by the worker,** through `pdfapp-engine/src/open.rs`. `pdfapp-core` must not
  depend on the engine, qpdf or PDFium.
- **No network** in the app, and **no passwords** in arguments, logs, settings or error messages. A
  password is a `Secret`, which cannot be printed or serialized by accident.
- **Every text people see** is in `crates/pdfapp-core/src/texts/`, in all the languages.
- **Dependencies** need a permissive license. No GPL, LGPL or AGPL.
- The visible name of the app is only in `pdfapp_core::APP_NAME`.

## Adding or finishing a tool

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
   - an error is a `PdfError` with an `ErrorCode`, which has a message in every language.

A tool may panic or crash on a hostile file: only that file fails. It must not loop for ever.
