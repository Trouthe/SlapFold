#!/bin/bash
# Uses Slapfold on real Linux desktops: puts stickers on folders, looks at the screen, and takes them off again.
# Run it inside its own session: dbus-run-session -- tests/linux.sh
cd "$(dirname "$0")/.." || exit 1
mkdir -p out; out=$PWD/out; picture=$PWD/src-tauri/icons/icon.png; failed=0
export HOME; HOME=$(mktemp -d); export XDG_DATA_HOME=$HOME/.local/share XDG_CONFIG_HOME=$HOME/.config XDG_RUNTIME_DIR; XDG_RUNTIME_DIR=$(mktemp -d)
export DISPLAY=:77 GSK_RENDERER=cairo LIBGL_ALWAYS_SOFTWARE=1 GTK_A11Y=none QT_QPA_PLATFORM=xcb XDG_SESSION_TYPE=x11
mkdir -p "$HOME"/{Desktop,Things/{Cats,Holiday,Taxes}} "$XDG_CONFIG_HOME"

check() { if [ "$2" = 0 ]; then echo "ok    $1"; else echo "FAIL  $1"; failed=$((failed + 1)); fi; }
save() { import -window root "$out/$1.png"; }
# How many pixels on the screen have the sticker's own red.
reds() {
  import -window root /tmp/now.png
  python3 -c "
from PIL import Image
print(sum(1 for r, g, b in Image.open('/tmp/now.png').convert('RGB').getdata() if r > 200 and g < 60 and b < 40))"
}
# wait_for SECONDS TEST NUMBER: waits until the red pixels compare that way.
wait_for() { for _ in $(seq $(($1 * 2))); do [ "$(reds)" "$2" "$3" ] && return 0; sleep 0.5; done; echo "      red pixels: $(reds)"; return 1; }

Xvfb :77 -screen 0 1280x800x24 >/dev/null 2>&1 & screen=$!
sleep 1; xsetroot -solid '#3a6ea5'; openbox >/dev/null 2>&1 & sleep 1

# ------------------------------------------------ file managers
look_in() { # NAME DESKTOP COMMAND...
  local name=$1 cats=$HOME/Things/Cats; export XDG_CURRENT_DESKTOP=$2; shift 2
  slapfold set "$picture" "$cats" sticker; check "$name: a sticker goes on a folder" $?
  "$@" "$HOME/Things" >"$out/$name.txt" 2>&1 & local app=$!
  wait_for 20 -gt 800; check "$name: shows it" $?
  save "$name-1-on"
  slapfold undo "$cats"; wait_for 8 -lt 200; check "$name: undo shows at once" $?
  save "$name-2-undone"
  slapfold set "$picture" "$cats" foil; wait_for 8 -gt 600; check "$name: a new one shows at once" $?
  save "$name-3-again"
  slapfold undo "$cats"
  [ -z "$(ls -A "$cats")" ] && ! gio info "$cats" | grep -q custom-icon; check "$name: undo leaves nothing behind" $?
  kill $app; wait $app 2>/dev/null; sleep 1
}
look_in nemo X-Cinnamon nemo --no-desktop
look_in nautilus GNOME nautilus --new-window
look_in dolphin KDE dolphin

kill $screen
echo "$failed failed"
exit $failed
