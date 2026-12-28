#!/bin/bash
# Installs a bundle of the Flatpak for this user and tests it on a screen without a monitor (Xvfb),
# with a session bus of its own and the real portals. Meant for a throwaway machine, such as that of
# CI: it installs the app, writes in the home and, with sudo, in /var/cache.
#   flatpak-test.sh pdfapp.flatpak
# Needs flatpak, the portals with their GTK backend, Xvfb, xprop, xdotool, ImageMagick, pyatspi,
# desktop-file-validate, appstreamcli and what `check.sh build` needs. PDFAPP_PAPERS names an
# already built `papers` example. Pictures and logs: $PDFAPP_SHOTS.
set -euo pipefail
[ $# = 1 ] || {
    echo "usage: flatpak-test.sh BUNDLE" >&2
    exit 2
}
bundle=$(realpath "$1")
. "$(dirname "$0")/env.sh"

export PDFAPP_ID=$(sed -n 's/.*APP_ID: &str = "\(.*\)";/\1/p' "$root/linux/src/lib.rs")
export PDFAPP_NAME=$(sed -n 's/.*APP_NAME: &str = "\(.*\)";/\1/p' "$root/crates/pdfapp-core/src/lib.rs")

desktop-file-validate "$root/linux/data/$PDFAPP_ID.desktop"
appstreamcli validate --no-net "$root/linux/data/$PDFAPP_ID.metainfo.xml"

flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
# --reinstall: also over a bundle of the same version installed before.
flatpak install --user --noninteractive --reinstall --bundle "$bundle"

if [ -z "${PDFAPP_PAPERS:-}" ]; then
    cargo build --quiet --locked --manifest-path "$root/linux/Cargo.toml" \
        --target-dir "$linux_target" --example papers
    PDFAPP_PAPERS=$linux_target/debug/examples/papers
fi
export PDFAPP_PAPERS PDFAPP_BIN=flatpak
mkdir -p "$PDFAPP_SHOTS"

# The one of the system: the document portal is mounted in it, and the sandbox has the same path.
export XDG_RUNTIME_DIR=/run/user/$(id -u)
[ -w "$XDG_RUNTIME_DIR" ] || {
    echo "flatpak-test.sh: $XDG_RUNTIME_DIR is not there" >&2
    exit 1
}

work=$(mktemp -d)
xvfb=
cleanup() {
    [ -z "$xvfb" ] || { kill "$xvfb" 2>/dev/null && wait "$xvfb" 2>/dev/null; } || true
    rm -rf "$work"
}
trap cleanup EXIT

mkfifo "$work/display"
Xvfb -noreset -displayfd 3 -screen 0 1920x1200x24 -nolisten tcp 3>"$work/display" >"$work/xvfb.log" 2>&1 &
xvfb=$!
read -r -t 20 number <"$work/display" || {
    echo "flatpak-test.sh: Xvfb did not start" >&2
    cat "$work/xvfb.log" >&2
    exit 1
}

# The portals are started by the bus, and see what it was started with.
export DISPLAY=:$number GDK_BACKEND=x11 GSK_RENDERER=cairo GTK_A11Y=atspi NO_AT_BRIDGE=0
export LANG=en_US.UTF-8 LC_ALL=en_US.UTF-8 LANGUAGE=en
export XDG_CURRENT_DESKTOP=pdfapp-test XDG_CONFIG_HOME="$work/config"
export XDG_DATA_DIRS="$HOME/.local/share/flatpak/exports/share:/usr/local/share:/usr/share"
export PYTHONPATH="$root/linux/tools" PYTHONDONTWRITEBYTECODE=1
unset WAYLAND_DISPLAY
mkdir -p "$XDG_CONFIG_HOME/xdg-desktop-portal"
printf '[preferred]\ndefault=gtk\n' >"$XDG_CONFIG_HOME/xdg-desktop-portal/portals.conf"

if ! timeout 900 dbus-run-session -- python3 -m unittest discover -v -s "$root/linux/tests/flatpak"; then
    echo "Flatpak tests FAILED. Pictures and logs: $PDFAPP_SHOTS" >&2
    exit 1
fi
