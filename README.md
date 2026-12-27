# pdfapp

PDF tools that work on your own computer: merge, split, rotate, compress, protect and more. It is
fast, free, and never sends your files anywhere: the program opens no network connection.

The name is temporary.

**Status: in development.** There is nothing to install yet. The foundations are here: the command
line works on macOS, Windows and Linux, and so far only `rotate` is complete. The other tools
answer "This tool is not ready yet". A native app for each system comes later, starting from the
Mac.

## Try it

You need [Rust](https://rustup.rs/) and a C++ compiler (Xcode command line tools, Visual Studio
Build Tools or GCC). The Rust version is pinned in `rust-toolchain.toml`.

```sh
cargo xtask fetch-pdfium            # once: downloads the library that draws pages
cargo build --release --workspace
target/release/pdfapp rotate --angle 90 --pages 1-3 document.pdf
```

The result is a new file, `document-rotated.pdf`, next to the original. Originals are never
changed. `pdfapp --help` lists the tools, `pdfapp rotate --help` the options of one of them.

- `--output DIR` puts the results in another folder.
- `--json` prints the outcome of each file for other programs.
- A password is asked on the terminal, or read with `--password-stdin`. It is never an argument.
- The exit code is 0 when everything is done, 1 when at least one file failed, 2 for a mistake in
  the command, 130 when cancelled.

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
- `crates/pdfapp-cli`: the command line, built from the catalogue in the core.
- `crates/pdfapp-testkit`: PDFs made in code, for the tests.

To work on it, see [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[0BSD](LICENSE): do what you want with it, no conditions. The libraries it uses have their own
permissive licenses.
