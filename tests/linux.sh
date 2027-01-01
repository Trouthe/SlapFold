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

Xvfb :77 -screen 0 1280x800x24 +extension GLX +extension Composite >/dev/null 2>&1 & screen=$!
sleep 1; openbox >/dev/null 2>&1 & manager=$!; sleep 1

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
gio mime image/png | grep -qi slapfold; check "pictures can be opened with Slapfold" $?
for app in packages/appimage/*.AppImage; do
  chmod +x "$app"; "$app" set "$picture" "$HOME/Things/Taxes" foil && gio info "$HOME/Things/Taxes" | grep -q custom-icon; check "the AppImage sets a sticker" $?
  "$app" undo "$HOME/Things/Taxes"; check "the AppImage takes it off" $?
  "$app" "$picture" >"$out/appimage.txt" 2>&1 & sleep 9; save appimage; kill $!; sleep 1
done
look_in nemo X-Cinnamon nemo --no-desktop
look_in nautilus GNOME nautilus --new-window
look_in dolphin KDE dolphin

# ------------------------------------------------ desktops with moving stickers
kill $manager; wait $manager 2>/dev/null
cats=$HOME/Desktop/Cats; mkdir -p "$cats" "$HOME/Desktop/Taxes"

log() { echo "$out/$name-player.txt"; }
# heard SECONDS TEXT: waits until the player says it.
heard() { for _ in $(seq $(($1 * 5))); do grep -q "$2" "$(log)" && return 0; sleep 0.2; done; return 1; }
place() { grep -o "is at [0-9]*,[0-9]*" "$(log)" | tail -1 | tr -dc '0-9,' | tr , ' '; }
# What changes on the screen within half a second: how many pixels, and from where to where.
moves() {
  import -window root /tmp/a.png; sleep 0.5; import -window root /tmp/b.png
  python3 -c "
from PIL import Image, ImageChops
d = ImageChops.difference(*(Image.open(f'/tmp/{i}.png').convert('RGB') for i in 'ab')).convert('L').point(lambda v: 255 * (v > 12))
print(sum(v > 0 for v in d.getdata()), *(d.getbbox() or (0, 0, 0, 0)))"
}
# Only the sticker may change, and it has to.
only_it() {
  local x y n a b c d; read -r x y <<<"$(place)"; read -r n a b c d <<<"$(moves)"
  echo "      $n pixels changed, in $a,$b to $c,$d. The sticker is at $x,$y."
  [ "$n" -gt 40 ] && [ "$a" -ge "$x" ] && [ "$b" -ge "$y" ] && [ "$c" -le $((x + 100)) ] && [ "$d" -le $((y + 100)) ]
}
used() { awk '{print $14 + $15}' "/proc/$player/stat"; }

play_on() { # NAME DESKTOP
  name=$1; export XDG_CURRENT_DESKTOP=$2
  slapfold set "$picture" "$cats" foil 24; check "$name: a moving sticker goes on a folder" $?
  sleep 3; save "$name-1-still"
  SLAPFOLD_LOUD=1 stdbuf -oL slapfold --player >"$(log)" 2>&1 & player=$!
  heard 20 "in view"; check "$name: the player finds it" $?
  sleep 1; only_it; check "$name: it moves, and nothing else does" $?
  save "$name-2-moving"

  local x y from before; read -r x y <<<"$(place)"; from="$x,$y"
  before=$(used); sleep 5; echo "      playing: $((($(used) - before) / 5))% of one core, $(awk '/^Pss:/{print int($2 / 1024)}' "/proc/$player/smaps_rollup") MB"
  xdotool mousemove $((x + 24)) $((y + 24)) sleep 0.3 mousedown 1 sleep 0.2
  for i in $(seq 1 15); do xdotool mousemove $((x + 24 + i * 20)) $((y + 24 + i * 14)) sleep 0.03; done
  save "$name-3-dragging"; xdotool mouseup 1; sleep 0.4; save "$name-4-dropped"
  xdotool mousemove 1100 700; sleep 2
  [ "$(place | tr ' ' ,)" != "$from" ]; check "$name: it follows a drag" $?
  only_it; check "$name: it moves in the new place, and nothing is left behind" $?
  save "$name-5-after"

  xterm -geometry 300x80+0+0 >/dev/null 2>&1 & local cover=$!
  heard 10 "is covered"; check "$name: it notices a window on top" $?
  sleep 1; before=$(used); sleep 5; echo "      covered: $(($(used) - before)) hundredths of a second in 5 seconds"
  [ $(($(used) - before)) -le 5 ]; check "$name: it rests while it is covered" $?
  save "$name-6-covered"; kill $cover; sleep 2
  only_it; check "$name: it moves again afterwards" $?

  slapfold >"$out/$name-app.txt" 2>&1 & local app=$!
  sleep 6; save "$name-7-app"
  timeout 5 slapfold "$picture"; check "$name: a second start hands the picture to the open window" $?
  sleep 3; save "$name-8-app-picture"; kill $app; sleep 1
  slapfold undo "$cats"; sleep 3; ! kill -0 $player 2>/dev/null; check "$name: the player leaves when nothing moves any more" $?
  save "$name-9-undone"; cat "$(log)"
  kill $player 2>/dev/null
}

gsettings set org.mate.Marco.general compositing-manager true
marco --composite >"$out/marco.txt" 2>&1 & manager=$!; sleep 2
caja --force-desktop --no-default-window >"$out/caja.txt" 2>&1 & icons=$!; sleep 4
play_on mate MATE
kill $icons $manager; sleep 1

cinnamon --replace >"$out/cinnamon.txt" 2>&1 & manager=$!; sleep 12
nemo-desktop >"$out/nemo-desktop.txt" 2>&1 & icons=$!; sleep 4
play_on cinnamon X-Cinnamon
kill $icons $manager

kill $screen
echo "$failed failed"
exit $failed
