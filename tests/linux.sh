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
# How many pixels on the screen have the color of the sticker: red, or green for the other one.
count() {
  import -window root /tmp/now.png
  python3 -c "
from PIL import Image
test = (lambda r, g, b: g > 180 and r < 40 and b < 80) if '$1' else (lambda r, g, b: r > 200 and g < 60 and b < 40)
print(sum(test(*p) for p in Image.open('/tmp/now.png').convert('RGB').getdata()))"
}
# wait_for SECONDS TEST NUMBER [green]: waits until the number of such pixels compares that way.
wait_for() { for _ in $(seq $(($1 * 2))); do [ "$(count "$4")" "$2" "$3" ] && return 0; sleep 0.5; done; echo "      pixels: $(count "$4")"; return 1; }
python3 -c "
from PIL import Image, ImageDraw
im = Image.new('RGBA', (600, 600)); ImageDraw.Draw(im).ellipse((60, 60, 540, 540), fill=(0, 200, 40, 255)); im.save('/tmp/leaf.png')
# A wallpaper with a lot going on, and none of those two colors.
im = Image.effect_noise((1280, 800), 90); im = Image.merge('RGB', [im.point(lambda v: v // 2 + 40), Image.linear_gradient('L').resize((1280, 800)).point(lambda v: v // 2), im.rotate(180).point(lambda v: v // 2 + 90)])
for i in range(60): ImageDraw.Draw(im).ellipse((i * 97 % 1280, i * 53 % 800, i * 97 % 1280 + 120, i * 53 % 800 + 90), fill=(i * 41 % 180, i * 67 % 170, 120 + i * 29 % 130))
im.save('/tmp/wall.png')"

Xvfb :77 -screen 0 1280x800x24 +extension GLX +extension Composite >/dev/null 2>&1 & screen=$!
sleep 1; dbus-update-activation-environment --all; openbox >/dev/null 2>&1 & manager=$!; sleep 1

# ------------------------------------------------ file managers
look_in() { # NAME DESKTOP COMMAND...
  local name=$1 cats=$HOME/Things/Cats; export XDG_CURRENT_DESKTOP=$2; shift 2
  slapfold set "$picture" "$cats" sticker; check "$name: a sticker goes on a folder" $?
  "$@" "$HOME/Things" >"$out/$name.txt" 2>&1 & local app=$!
  wait_for 20 -gt 500; check "$name: shows it" $?
  save "$name-1-on"
  slapfold undo "$cats"; wait_for 8 -lt 200; check "$name: undo shows at once" $?
  save "$name-2-undone"
  slapfold set "$picture" "$cats" foil; wait_for 8 -gt 400; check "$name: a new one shows at once" $?
  save "$name-3-again"
  slapfold set /tmp/leaf.png "$cats" sticker; wait_for 8 -lt 200 && wait_for 8 -gt 300 green; check "$name: another one takes its place at once" $?
  save "$name-4-other"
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
look_in caja MATE caja --no-desktop
look_in pcmanfm-qt LXQt pcmanfm-qt
# The menu of a picture, which is the green one here. Dolphin shows no small version of it, so its place is given.
menu_of() { # NAME DESKTOP COMMAND...
  local name=$1; export XDG_CURRENT_DESKTOP=$2; shift 2
  "$@" "$HOME/Pictures" >/dev/null 2>&1 & local app=$!
  wait_for 6 -gt 300 green >/dev/null; sleep 2
  xdotool mousemove $(python3 -c "
from PIL import Image
im = Image.open('/tmp/now.png').convert('RGB'); w = im.width
at = [(i % w, i // w) for i, (r, g, b) in enumerate(im.getdata()) if g > 180 and r < 40 and b < 80]
print(*([sum(a) // len(at) for a in zip(*at)] or (585, 235)))") click 3
  sleep 2; save "$name-5-menu"; kill $app; wait $app 2>/dev/null; sleep 1
}
mkdir -p "$HOME/Pictures"; cp /tmp/leaf.png "$HOME/Pictures/"
menu_of nemo X-Cinnamon nemo --no-desktop
menu_of dolphin KDE dolphin
# XFCE's file manager only learned it later. An older one gets a clear answer, and nothing on the folder.
XDG_CURRENT_DESKTOP=XFCE slapfold set "$picture" "$HOME/Things/Cats" sticker 2>&1 | grep "Thunar learned it" && [ -z "$(ls -A "$HOME/Things/Cats")" ]; check "thunar: says when it is too old" $?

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
# Only the sticker may change, and it has to. Its place can be given, if the player has named others since.
only_it() {
  local x y n a b c d; read -r x y <<<"${1:-$(place)}"; read -r n a b c d <<<"$(moves)"
  echo "      $n pixels changed, in $a,$b to $c,$d. The sticker is at $x,$y."
  [ "$n" -gt 40 ] && [ "$a" -ge "$x" ] && [ "$b" -ge "$y" ] && [ "$c" -le $((x + 100)) ] && [ "$d" -le $((y + 100)) ]
}
used() { awk '{print $14 + $15}' "/proc/$player/stat"; }
cost() { awk -v t=$(($(used) - $2)) -v w="$1" '/^Pss:/{printf "      %s: %.1f%% of one core, %.0f MB\n", w, t / 5, $2 / 1024}' "/proc/$player/smaps_rollup"; }

play_on() { # NAME DESKTOP
  name=$1; export XDG_CURRENT_DESKTOP=$2
  slapfold set "$picture" "$cats" foil 24; check "$name: a moving sticker goes on a folder" $?
  sleep 3; save "$name-1-still"
  SLAPFOLD_LOUD=1 stdbuf -oL slapfold --player >"$(log)" 2>&1 & player=$!
  heard 20 "in view"; check "$name: the player finds it" $?
  sleep 1; only_it; check "$name: it moves, and nothing else does" $?
  save "$name-2-moving"

  local x y from before; read -r x y <<<"$(place)"; from="$x,$y"
  before=$(used); sleep 5; cost playing "$before"
  xdotool mousemove $((x + 24)) $((y + 24)) sleep 0.3 mousedown 1 sleep 0.2
  for i in $(seq 1 15); do xdotool mousemove $((x + 24 + i * 20)) $((y + 24 + i * 14)) sleep 0.03; done
  save "$name-3-dragging"; xdotool mouseup 1; sleep 0.4; save "$name-4-dropped"
  xdotool mousemove 1100 700; sleep 2
  [ "$(place | tr ' ' ,)" != "$from" ]; check "$name: it follows a drag" $?
  only_it; check "$name: it moves in the new place, and nothing is left behind" $?
  save "$name-5-after"

  rm "$cats/.directory"; gio set -t unset "$cats" metadata::custom-icon; sleep 1; wait_for 25 -gt 400
  check "$name: a wiped sticker comes back" $?; sleep 2; only_it; check "$name: and moves again" $?

  xterm -geometry 300x80+0+0 >/dev/null 2>&1 & local cover=$!
  heard 10 "is covered"; check "$name: it notices a window on top" $?
  sleep 1; before=$(used); sleep 5; echo "      covered: $(($(used) - before)) hundredths of a second in 5 seconds"
  [ $(($(used) - before)) -le 5 ]; check "$name: it rests while it is covered" $?
  save "$name-6-covered"; kill $cover; sleep 2
  only_it; check "$name: it moves again afterwards" $?

  local spot; spot=$(place)
  for i in $(seq 19); do mkdir "$HOME/Desktop/More $i"; slapfold set "$picture" "$HOME/Desktop/More $i" foil 24; done
  heard 20 "20 moving"; sleep 4; before=$(used); sleep 5; cost "playing 20" "$before"; save "$name-7-twenty"
  for i in $(seq 19); do slapfold undo "$HOME/Desktop/More $i"; rmdir "$HOME/Desktop/More $i"; done; sleep 1

  slapfold >"$out/$name-app.txt" 2>&1 & local app=$!
  sleep 6; save "$name-8-app"
  timeout 5 slapfold "$picture"; check "$name: a second start hands the picture to the open window" $?
  sleep 3; save "$name-9-app-picture"
  # "Put on a folder", at the bottom right, asks which one.
  local w left top wide high; w=$(xdotool search --onlyvisible --name '^Slapfold$' | tail -1)
  read -r left top wide high <<<"$(xwininfo -id "$w" | awk '/Absolute upper-left|Width:|Height:/ {printf "%s ", $NF}')"
  xdotool mousemove $((left + wide - 90)) $((top + high - 38)) sleep 0.3 click 1; sleep 3; save "$name-9-app-folder"
  [ "$(xdotool search --onlyvisible --class slapfold 2>/dev/null | while read -r i; do xdotool getwindowname "$i"; done | grep -vc '^Slapfold')" -gt 0 ]
  check "$name: a click in the window asks for a folder" $?
  kill $app; sleep 1
  kill $player; wait $player 2>/dev/null; gio launch "$XDG_CONFIG_HOME/autostart/slapfold.desktop"
  sleep 3; player=$(pgrep -f "slapfold --player"); [ -n "$player" ]; check "$name: it starts at login" $?
  only_it "$spot"; check "$name: and plays again" $?
  slapfold undo "$cats"; sleep 3; ! kill -0 $player 2>/dev/null; check "$name: the player leaves when nothing moves any more" $?
  save "$name-10-undone"; cat "$(log)"
  kill $player 2>/dev/null
}

gsettings set org.mate.background picture-filename /tmp/wall.png
gsettings set org.cinnamon.desktop.background picture-uri file:///tmp/wall.png
gsettings set org.mate.Marco.general compositing-manager true
marco --composite >"$out/marco.txt" 2>&1 & manager=$!; sleep 2
caja --force-desktop --no-default-window >"$out/caja.txt" 2>&1 & icons=$!; sleep 4
play_on mate MATE
kill $icons $manager; sleep 1

cinnamon --replace >"$out/cinnamon.txt" 2>&1 & manager=$!; sleep 12
# Nemo sorts the icons by itself unless it is told not to.
mkdir -p "$XDG_CONFIG_HOME/nemo"; printf '[desktop-monitor-0]\nnemo-icon-view-auto-layout=false\n' >"$XDG_CONFIG_HOME/nemo/desktop-metadata"
nemo-desktop >"$out/nemo-desktop.txt" 2>&1 & icons=$!; sleep 4
play_on cinnamon X-Cinnamon
kill $icons $manager; sleep 1

# Plasma's desktop shows stickers too, standing still.
export XDG_CURRENT_DESKTOP=KDE; slapfold set "$picture" "$cats" foil
kwin_x11 >"$out/kwin.txt" 2>&1 & manager=$!; plasmashell >"$out/plasma.txt" 2>&1 & icons=$!
wait_for 40 -gt 400; check "plasma: the desktop shows it" $?; sleep 3; save plasma-1-on
slapfold undo "$cats"; wait_for 8 -lt 200; check "plasma: undo shows at once" $?; save plasma-2-undone
kill $icons $manager

kill $screen
echo "$failed failed"
exit $failed
