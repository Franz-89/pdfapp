#!/bin/bash
# Builds and tests the Linux app, in Fedora with the packages of packages.txt.
#   check.sh [build|lint|test|ui|release|first_page|scroll]...
#                            without arguments, build to release in this order
set -euo pipefail
. "$(dirname "$0")/env.sh"
cd "$root"

# Puts the worker and PDFium beside the app, where a package has them.
place() { # profile
    CARGO_TARGET_DIR="$root_target" cargo build --locked -p pdfapp-worker ${1:+--$1}
    (cd linux && CARGO_TARGET_DIR="$linux_target" cargo build --locked ${1:+--$1})
    install -m 755 "$root_target/${1:-debug}/pdfapp-worker" "$linux_target/${1:-debug}/"
    install -m 644 vendor/pdfium/libpdfium.so "$linux_target/${1:-debug}/"
}

in_linux() { (cd linux && CARGO_TARGET_DIR="$linux_target" "$@"); }

# CI keeps it from one time to the next, and only building xtask would take minutes.
pdfium() {
    [ "${PDFIUM_IS_READY:-}" = true ] || CARGO_TARGET_DIR="$root_target" cargo xtask fetch-pdfium
}

build() {
    pdfium
    place
    # Makes and reads the PDFs of the UI tests.
    in_linux cargo build --locked --example papers
}

lint() {
    in_linux cargo fmt --check
    in_linux cargo clippy --locked --all-targets -- -D warnings
}

test_() { in_linux cargo test --locked; }

ui() { PDFAPP_BIN="$linux_target/debug/pdfapp" linux/tools/ui.sh; }

release() {
    pdfium
    place release
    for _ in 1 2 3; do
        PDFAPP_BIN="$linux_target/release/pdfapp" linux/tools/ui.sh launch
    done
    first_page
}

# How long until a document is seen, and the memory. Only to know: no two machines are the same.
first_page() { PDFAPP_BIN="$linux_target/release/pdfapp" linux/tools/ui.sh first_page; }

# How smooth thousands of pages are, after `release`. Not in CI, whose computers are shared.
scroll() {
    for scale in 1 2; do
        PDFAPP_BIN="$linux_target/release/pdfapp" linux/tools/ui.sh scroll 5000 "$scale"
    done
}

[ $# -gt 0 ] || set -- build lint test ui release
for step in "$@"; do
    echo "== $step"
    case $step in
        test) test_ ;;
        build | lint | ui | release | first_page | scroll) "$step" ;;
        *)
            echo "check.sh: unknown step $step" >&2
            exit 2
            ;;
    esac
done
