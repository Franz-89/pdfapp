#!/usr/bin/env bash
# Builds the Mac app: the worker, the bridge to the Rust core, the Swift program, the bundle and its disk image.
# Usage: build.sh [release|debug] [--no-dmg]   (default: release)
#
# release: for Apple Silicon and Intel, with the .dmg. debug: only for this Mac, quick, without the .dmg. In both
# the Rust parts are optimized: without it they are too slow even to try the app.
#
# When a library cannot be compiled for the other processor, ARCHS="arm64" builds the release for one.
set -euo pipefail
export PATH="/opt/homebrew/opt/rustup/bin:$PATH"
# Rust, C++ and Swift all build for the oldest system the app runs on.
export MACOSX_DEPLOYMENT_TARGET=14.0

usage() { echo "usage: $0 [release|debug] [--no-dmg]" >&2; exit 2; }
profile=release
dmg=yes
for argument in "$@"; do
  case "$argument" in
    release|debug) profile="$argument" ;;
    --no-dmg) dmg=no ;;
    *) usage ;;
  esac
done
[ "$profile" = debug ] && dmg=no

here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/.." && pwd)"
jobs="${CARGO_BUILD_JOBS:-4}"
if [ "$profile" = release ]; then archs="${ARCHS:-arm64 x86_64}"; else archs="$(uname -m)"; fi

# The name and the version are only in the Rust sources.
name="$(sed -n 's/^pub const APP_NAME: &str = "\(.*\)";$/\1/p' "$root/crates/pdfapp-core/src/lib.rs")"
version="$(sed -n 's/^version = "\(.*\)"$/\1/p' "$root/Cargo.toml" | head -1)"
[ -n "$name" ] && [ -n "$version" ] || { echo "cannot find the name or the version" >&2; exit 1; }

echo "== $name $version, $profile ($archs)"
[ -f "$root/vendor/pdfium/libpdfium.dylib" ] || (cd "$root" && cargo xtask fetch-pdfium)

# --- Rust
workers=()
swift_archs=()
for arch in $archs; do
  case "$arch" in
    arm64) target=aarch64-apple-darwin ;;
    x86_64) target=x86_64-apple-darwin ;;
    *) echo "unknown processor: $arch" >&2; exit 2 ;;
  esac
  (cd "$root" && cargo build --release --locked -j "$jobs" -p pdfapp-worker --target "$target")
  workers+=("$root/target/$target/release/pdfapp-worker")
  swift_archs+=(--arch "$arch")
done
if [ "${#workers[@]}" -gt 1 ]; then "$here/ffi/generate-swift.sh" --release --universal
else "$here/ffi/generate-swift.sh" --release; fi

# --- Swift
cd "$here"
if [ "$profile" = debug ]; then swift_archs=(); fi
swift build -c "$profile" ${swift_archs[@]+"${swift_archs[@]}"} --product Pdfapp
program="$(swift build -c "$profile" ${swift_archs[@]+"${swift_archs[@]}"} --show-bin-path)/Pdfapp"

# --- Bundle
app="$here/build/$name.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Frameworks" "$app/Contents/Resources"
cp "$program" "$app/Contents/MacOS/$name"
lipo -create "${workers[@]}" -output "$app/Contents/MacOS/pdfapp-worker"
cp "$root/vendor/pdfium/libpdfium.dylib" "$app/Contents/Frameworks/"
sed -e "s/@NAME@/$name/g" -e "s/@VERSION@/$version/g" Info.plist > "$app/Contents/Info.plist"
plutil -lint -s "$app/Contents/Info.plist"

# The colours are in the catalogue of the sources; the icon is drawn by the app itself.
assets="$here/build/Assets.xcassets"
rm -rf "$assets"
cp -R Assets.xcassets "$assets"
"$program" --write-icon "$assets/AppIcon.appiconset"
xcrun actool "$assets" --compile "$app/Contents/Resources" --platform macosx --minimum-deployment-target 14.0 \
  --app-icon AppIcon --accent-color AccentColor --output-partial-info-plist "$here/build/assets.plist" \
  --errors --output-format human-readable-text > "$here/build/actool.log" || { cat "$here/build/actool.log" >&2; exit 1; }
[ -f "$app/Contents/Resources/AppIcon.icns" ] || { echo "the icon was not made: see build/actool.log" >&2; exit 1; }

python3 tools/collect-licenses.py "$root" "$app/Contents/Resources/Licenses"

if [ "$profile" = release ]; then strip -x "$app/Contents/MacOS/$name"; fi

# From the inside out. "-" is a signature without an identity: Apple Silicon refuses programs without any.
codesign --force --sign - "$app/Contents/Frameworks/libpdfium.dylib"
codesign --force --sign - "$app/Contents/MacOS/pdfapp-worker"
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"
echo "== $app ($(lipo -archs "$app/Contents/MacOS/$name"))"

# --- Disk image
if [ "$dmg" = yes ]; then
  image="$here/build/$name-$version.dmg"
  folder="$here/build/dmg"
  rm -rf "$folder" "$image"
  mkdir -p "$folder"
  cp -R "$app" "$folder/"
  ln -s /Applications "$folder/Applications"
  hdiutil create -quiet -volname "$name" -srcfolder "$folder" -fs HFS+ -format ULFO "$image"
  rm -rf "$folder"
  echo "== $image ($(du -h "$image" | cut -f1 | tr -d ' '))"
fi
