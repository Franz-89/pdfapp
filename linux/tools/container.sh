#!/bin/bash
# Builds and tests the Linux app in a container: for a computer that is not Fedora, a Mac too.
#   linux/tools/container.sh                  everything, as CI does
#   linux/tools/container.sh check.sh test    one step of check.sh
#   linux/tools/container.sh ui.sh shot --scheme dark --lang it
# Screenshots and logs end up in linux/shots. What it creates in Docker is named pdfapp-linux-*.
set -euo pipefail
tools=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$tools/../.." && pwd)
rust=$(sed -n 's/^channel *= *"\(.*\)"/\1/p' "$root/rust-toolchain.toml")
docker build --quiet --build-arg RUST_VERSION="$rust" -t pdfapp-linux-dev "$tools" >/dev/null
[ $# -gt 0 ] || set -- check.sh
command=$1
shift
# The volume over vendor/ keeps the PDFium of Linux apart from the one of this computer.
exec docker run --rm --init --name "pdfapp-linux-run-$$" \
    --memory "${PDFAPP_MEMORY:-4g}" --env CARGO_BUILD_JOBS="${PDFAPP_JOBS:-4}" \
    --env PDFAPP_RENDERER \
    -v "$root":/src -w /src \
    -v pdfapp-linux-target:/target \
    -v pdfapp-linux-cargo:/opt/cargo/registry \
    -v pdfapp-linux-vendor:/src/vendor \
    pdfapp-linux-dev "linux/tools/$command" "$@"
