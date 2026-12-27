#!/usr/bin/env bash
# Builds pdfapp-ffi and generates the Swift code that calls it, where the Swift package expects them:
# header and module map in macos/Sources/PdfappFFI, pdfapp_ffi.swift in macos/Sources/PdfappCore.
# Usage: generate-swift.sh [--debug|--release] [--universal]   (default: --release, only for this Mac)
# --universal builds for both processors and joins the two libraries.
set -euo pipefail
export PATH="/opt/homebrew/opt/rustup/bin:$PATH"
# The same oldest system as the app, or the linker warns about every object.
export MACOSX_DEPLOYMENT_TARGET=14.0

profile=release
universal=no
for arg in "$@"; do
  case "$arg" in
    --debug) profile=debug ;;
    --release) profile=release ;;
    --universal) universal=yes ;;
    *) echo "usage: $0 [--debug|--release] [--universal]" >&2; exit 2 ;;
  esac
done

here="$(cd "$(dirname "$0")" && pwd)"
ffi_out="$here/../Sources/PdfappFFI"
core_out="$here/../Sources/PdfappCore"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
cd "$here"

jobs="${CARGO_BUILD_JOBS:-4}"
flags=(--locked -j "$jobs")
[ "$profile" = release ] && flags+=(--release)
case "$(uname -m)" in
  arm64) host=aarch64-apple-darwin ;;
  *) host=x86_64-apple-darwin ;;
esac
targets=("$host")
[ "$universal" = yes ] && targets=(aarch64-apple-darwin x86_64-apple-darwin)

libraries=()
for target in "${targets[@]}"; do
  cargo build "${flags[@]}" --target "$target"
  libraries+=("$here/target/$target/$profile/libpdfapp_ffi.a")
done

# The generator reads the names from the library itself.
cargo run "${flags[@]}" --target "$host" --features bindgen --bin uniffi-bindgen -- \
  generate --library "$here/target/$host/$profile/libpdfapp_ffi.dylib" --language swift --no-format --out-dir "$work"

mkdir -p "$ffi_out" "$core_out"
# Written only when they change, so that the Swift package is not compiled again for nothing.
install_if_changed() { cmp -s "$1" "$2" || cp "$1" "$2"; }
install_if_changed "$work/pdfapp_ffiFFI.h" "$ffi_out/pdfapp_ffiFFI.h"
install_if_changed "$work/pdfapp_ffiFFI.modulemap" "$ffi_out/module.modulemap"
install_if_changed "$work/pdfapp_ffi.swift" "$core_out/pdfapp_ffi.swift"

# The package always links this copy, whatever its own configuration: code and library generated
# from different builds would refuse to work together at launch.
mkdir -p "$here/target/swift"
lipo -create "${libraries[@]}" -output "$here/target/swift/libpdfapp_ffi.a"
echo "Bridge ready ($profile, $(lipo -archs "$here/target/swift/libpdfapp_ffi.a"))"
