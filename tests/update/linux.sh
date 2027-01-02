#!/bin/bash
# Uses an old Slapfold on a Linux screen, and lets it replace itself. Run tests/update/build.sh first.
# Run it inside its own session: dbus-run-session -- tests/update/linux.sh
cd "$(dirname "$0")/../.." || exit 1
failed=0; fetched=0; root=$PWD; HOME=$(mktemp -d)
export HOME XDG_DATA_HOME=$HOME/.local/share XDG_CONFIG_HOME=$HOME/.config DISPLAY=:78 LIBGL_ALWAYS_SOFTWARE=1 XDG_SESSION_TYPE=x11 XDG_CURRENT_DESKTOP=GNOME
app=$HOME/Apps/Slapfold.AppImage; cats=$HOME/Cats; list=$XDG_DATA_HOME/slapfold/folders.json
mkdir -p "$HOME/Apps" "$cats"

check() { if [ "$2" = 0 ]; then echo "ok    $1"; else echo "FAIL  $1"; failed=$((failed + 1)); fi; }
wait_for() { local end=$((SECONDS + $1)); shift; while [ $SECONDS -lt $end ]; do "$@" && return 0; sleep 0.2; done; return 1; }
shot() { import -window root "out/shots/$1.png"; }
window() { w=$(xdotool search --onlyvisible --name '^Slapfold$' 2>/dev/null | tail -1); [ -n "$w" ]; }
# The blue Update button sits at the top right of the window.
news() {
  window || return 1
  # xdotool counts the title bar twice here, so it isn't asked.
  read -r left top wide <<<"$(xwininfo -id "$w" | awk '/Absolute upper-left|Width:/ {printf "%s ", $NF}')"
  x=$((left + wide - 55)); y=$((top + 66))
  read -r r _ b <<<"$(import -window root -crop "1x1+$((x - 28))+$((y - 10))" -depth 8 rgb:- | od -An -tu1)"
  [ "$b" -gt 190 ] && [ "$r" -lt 100 ]
}
click() { xdotool mousemove "$1" "$2" sleep 0.2 click 1 sleep 0.1 mousemove 5 790; }
open_app() { "$app" >>out/app.txt 2>&1 & wait_for 25 window; sleep 2; }
close_app() { pkill -x slapfold; wait_for 5 gone; }
gone() { ! pgrep -x slapfold >/dev/null; }
is() { cmp -s "$app" "$(echo out/"$1"/*.AppImage)"; }

Xvfb :78 -screen 0 1280x800x24 +extension GLX >/dev/null 2>&1 & screen=$!
sleep 1; openbox >/dev/null 2>&1 &
python3 tests/update/server.py out/site 2>out/server.log & server=$!
cp out/old/*.AppImage "$app"; chmod +x "$app"; is old; check "the old version is in place" $?
"$app" set "$root/src-tauri/icons/icon.png" "$cats" sticker; before=$(cat "$list")

echo "-- nothing released yet"
open_app; sleep 2; shot 1-no-release
grep -q "GET /latest.json.* 404" out/server.log; check "it asked and was told there is nothing" $?
! news; check "and says nothing about it" $?
close_app

for trick in forged renamed; do
  echo "-- a $trick update"
  cp out/$trick.json out/site/latest.json; open_app
  wait_for 8 news; check "it says there is a newer version" $?
  [ $trick = forged ] && shot 2-news
  click $x $y; sleep 7; shot 3-$trick
  fetched=$((fetched + 1)); [ "$(grep -c 'GET /.*AppImage.* 200' out/server.log)" = $fetched ]; check "it fetches the $trick one" $?
  is old; check "and refuses it, so nothing changed" $?
  news; check "the app carries on and offers it again" $?
  close_app
done

echo "-- a real update"
cp out/good.json out/site/latest.json; open_app
wait_for 8 news; check "it says there is a newer version" $?
click $((x - 75)) $y; sleep 0.5; ! news; check "Later hides it" $?
close_app; open_app
wait_for 8 news; check "until the app is opened again" $?
old=$(pgrep -x slapfold | head -1); click $x $y; sleep 2; shot 5-downloading
wait_for 30 is new; check "the new version is in place" $?
again() { local now; now=$(pgrep -x slapfold | head -1); [ -n "$now" ] && [ "$now" != "$old" ] && ! kill -0 "$old" 2>/dev/null && window; }
wait_for 20 again; check "it opened again by itself" $?
sleep 4; shot 6-updated
! news; check "and there is nothing newer" $?
[ "$(cat "$list")" = "$before" ] && gio info "$cats" | grep -q custom-icon; check "the list and the sticker are still there" $?
close_app
"$app" undo "$cats"; [ -z "$(ls -A "$cats")" ]; check "undo still works" $?

kill $server $screen
echo "--- server"; cut -c1-160 out/server.log; echo "--- app"; tail -20 out/app.txt
echo "$failed failed"
exit $failed
