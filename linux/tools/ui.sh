#!/bin/bash
# Runs the app on a screen without a monitor (Xvfb) with its own session bus.
#   ui.sh                    every test of linux/tests/ui
#   ui.sh test_window.py     the tests of one file
#   ui.sh part PART          a part of them, for three computers: `pixels`, the comparison of the editor with the
#                            saved file; `editor`, the other files of the editor; `app`, all the rest
#   ui.sh shot [--size 960x640] [--scale 2] [--scheme dark] [--lang it] [--name x]
#                            opens the app like this and takes a picture of the window
#   ui.sh gallery [--only x] a picture of every screen, with the same choices as shot
#   ui.sh launch             how long the start takes
#   ui.sh first_page         how long until a document is seen, and the memory
#   ui.sh scroll [PAGES [SCALE]]
#                            how long the frames take scrolling over the pages of a long document
#   ui.sh editor [WIDTH HEIGHT SCALE]
#                            how soon a page is seen in the editor, and how long its frames take
#   ui.sh pieces [KIND|FILE [WIDTH HEIGHT SCALE]]
#                            the same for the lines and images that are in a document
# PDFAPP_SCREEN is how large that screen is, such as 3840x2160.
# PDFAPP_RENDERER is how GTK paints: cairo, without a graphics card, or gl and vulkan.
# The app is $PDFAPP_BIN, by default the debug build of check.sh. Pictures and logs: $PDFAPP_SHOTS.
set -euo pipefail
. "$(dirname "$0")/env.sh"
tools="$root/linux/tools"
export PDFAPP_BIN=${PDFAPP_BIN:-$linux_target/debug/pdfapp}
[ -x "$PDFAPP_BIN" ] || {
    echo "ui.sh: no app at $PDFAPP_BIN: run check.sh build first" >&2
    exit 1
}
export PDFAPP_PAPERS=${PDFAPP_PAPERS:-$linux_target/debug/examples/papers}
mkdir -p "$PDFAPP_SHOTS"

work=$(mktemp -d)
xvfb=
cleanup() {
    [ -z "$xvfb" ] || { kill "$xvfb" 2>/dev/null && wait "$xvfb" 2>/dev/null; } || true
    rm -rf "$work"
}
trap cleanup EXIT

# Larger than any window the tests open, also at twice the size. Xvfb writes the number of the
# display it chose when it is ready. It keeps what is told to it when an app ends.
mkfifo "$work/display"
Xvfb -noreset -displayfd 3 -screen 0 ${PDFAPP_SCREEN:-2560x1800}x24 -nolisten tcp 3>"$work/display" >"$work/xvfb.log" 2>&1 &
xvfb=$!
read -r -t 20 number <"$work/display" || {
    echo "ui.sh: Xvfb did not start" >&2
    cat "$work/xvfb.log" >&2
    exit 1
}

export DISPLAY=:$number GDK_BACKEND=x11 GSK_RENDERER=${PDFAPP_RENDERER:-cairo} GTK_A11Y=atspi NO_AT_BRIDGE=0
export XDG_RUNTIME_DIR="$work" PYTHONPATH="$tools" PYTHONDONTWRITEBYTECODE=1
unset WAYLAND_DISPLAY

case ${1:-} in
    shot | gallery | launch | scroll | first_page | editor | pieces)
        script=$1
        shift
        dbus-run-session -- python3 "$tools/$script.py" "$@"
        ;;
    *)
        tests="$root/linux/tests/ui"
        if [ "${1:-}" = part ]; then
            # A new file is in one of them by itself.
            files=$(cd "$tests" && ls test_*.py)
            case ${2:-} in
                pixels) files=$(grep '^test_editor_pixels' <<<"$files") ;;
                editor) files=$(grep '^test_editor' <<<"$files" | grep -v '^test_editor_pixels') ;;
                app) files=$(grep -v '^test_editor' <<<"$files") ;;
                *) echo "ui.sh: a part is pixels, editor or app" >&2 && exit 2 ;;
            esac
            export PYTHONPATH="$tests:$PYTHONPATH"
            # shellcheck disable=SC2086 # One word for each file.
            set -- -v ${files//.py/}
        else
            set -- discover -v -s "$tests" -p "${1:-test_*.py}"
        fi
        if ! dbus-run-session -- python3 -m unittest "$@"; then
            echo "UI tests FAILED. Pictures and logs: $PDFAPP_SHOTS" >&2
            exit 1
        fi
        ;;
esac
