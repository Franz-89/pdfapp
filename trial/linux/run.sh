#!/bin/bash
# In the container, on a virtual screen: run.sh measure | run.sh drive A 0
export XDG_RUNTIME_DIR=$(mktemp -d) GDK_BACKEND=x11 GSK_RENDERER=cairo GTK_A11Y=atspi NO_AT_BRIDGE=0 LANG=en_US.UTF-8 GTK_IM_MODULE=ibus HOME=$(mktemp -d)
Xvfb :77 -screen 0 1200x900x24 -nolisten tcp >/dev/null 2>&1 & x=$!
sleep 1; export DISPLAY=:77; cd /src/trial/linux
if [ "$1" = measure ]; then dbus-run-session -- /t/debug/trial measure 2>&1
else dbus-run-session -- bash -c "setxkbmap us -variant intl 2>/dev/null; ibus-daemon -x -r >/dev/null 2>&1 & sleep 3; PYTHONDONTWRITEBYTECODE=1 python3 drive.py $2 $3" 2>&1; fi
kill $x
