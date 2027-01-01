#!/bin/bash
# Uses an old Slapfold on a real Mac, and lets it replace itself. Run tests/update/build.sh first.
# It changes /Applications and the desktop, so it is meant for the build machine.
[ -n "${CI:-}" ] || { echo "This is meant for the build machine."; exit 1; }
cd "$(dirname "$0")/../.." || exit 1
failed=0
check() { if [ "$2" = 0 ]; then echo "ok    $1"; else echo "FAIL  $1"; failed=$((failed + 1)); fi; }
swiftc -O tests/update/hand.swift -o out/hand
hand=out/hand app=/Applications/Slapfold.app exe=/Applications/Slapfold.app/Contents/MacOS/slapfold
version() { /usr/libexec/PlistBuddy -c "Print CFBundleShortVersionString" $app/Contents/Info.plist; }
window() { pgrep -f 'Slapfold.app/Contents/MacOS/slapfold$'; }
player() { pgrep -f 'slapfold --player$'; }
shot() { screencapture -x "out/shots/$1.png"; }
waitfor() { local end=$((SECONDS + $1)); shift; while ((SECONDS < end)); do "$@" && return 0; sleep 0.2; done; return 1; }
on_screen() { spot=$($hand window "$(window | head -1)"); }
find_button() { # the spot where the Update button would be
  waitfor 20 on_screen
  read -r x y w h <<< "$spot"
  bx=$((x + w - 55)) by=$((y + 66))
}
open_app() { open "${1:-$app}"; find_button; }
news() { $hand blue $((bx - 28)) $((by - 10)); }
no_news() { ! news; }
gone() { ! window > /dev/null; }
in_front() { [ "$($hand front)" = "$(window)" ]; }
# "Put on a folder" is only there once a picture is open.
drawn() { $hand blue $((x + w - 35)) $((y + h - 38)) && $hand drawn $((x + w / 2)) $((y + 230)); }
open_twice() { # the second time with something else in front
  open -b com.apple.finder; sleep 1; in_front && echo "  (Finder didn't come to the front)"
  open "$@"; waitfor 5 in_front; check "opening it again brings the same window to the front" $?
}
close_app() { kill $(window); waitfor 5 gone; }
is() { [ "$(version)" = "$1" ]; }

python3 tests/update/server.py out/site 2> out/server.log & server=$!
trap 'kill $server' EXIT
ditto out/old/Slapfold.app $app
is 0.1.0; check "the old version is in place" $?
# The question macOS asks about Finder can't be clicked here, so the answer is written down first.
sqlite3 "$HOME/Library/Application Support/com.apple.TCC/TCC.db" "INSERT OR REPLACE INTO access (service, client, client_type, auth_value, auth_reason, auth_version, indirect_object_identifier_type, indirect_object_identifier, flags, last_modified) VALUES ('kTCCServiceAppleEvents', 'io.github.trouthe.slapfold', 0, 2, 3, 1, 0, 'com.apple.finder', 0, $(date +%s));" || echo "  (the answer couldn't be written)"
mkdir -p ~/Desktop/Cats ~/Desktop/Taxes
$exe set src-tauri/icons/icon.png ~/Desktop/Cats foil 24
$exe set src-tauri/icons/icon.png ~/Desktop/Taxes sticker
before=$($exe list)
echo "$before"

echo "-- nothing released yet"
open_app
sleep 3
shot 1-no-release
grep -q "GET /latest.json.* 404" out/server.log; check "it asked and was told there is nothing" $?
no_news; check "and says nothing about it" $?
waitfor 10 player > /dev/null; check "moving stickers have a player" $?
open_twice $app
close_app

echo "-- opening it while only the player runs"
open_app
window > /dev/null; check "the window opens" $?
open_twice $app
open -a $app docs/hero.png; SECONDS=0; waitfor 15 drawn; check "a picture arrives in the open window (${SECONDS} s)" $?; shot 1-picture-in-open-window
close_app
open -a $app docs/hero.png; find_button; SECONDS=0; waitfor 15 drawn; check "a picture opens the window too, and shows up (${SECONDS} s)" $?; shot 1-picture-opens-window
open_twice $app
close_app

for trick in forged renamed; do
  echo "-- a $trick update"
  cp out/$trick.json out/site/latest.json
  open_app
  waitfor 8 news; check "it says there is a newer version" $?
  [ $trick = renamed ] || shot 2-news
  $hand click $bx $by
  sleep 7
  shot 3-$trick
  is 0.1.0 && codesign --verify --deep $app; check "the $trick one is refused, and nothing changed" $?
  window > /dev/null; check "the app carries on" $?
  news; check "and offers it again" $?
  close_app
done

echo "-- opened from a disk nobody can write to"
cp out/good.json out/site/latest.json
hdiutil create -quiet -srcfolder out/old/Slapfold.app -volname Slapfold -format UDRO out/disk.dmg
hdiutil attach -quiet -nobrowse -readonly out/disk.dmg
open_app /Volumes/Slapfold/Slapfold.app
waitfor 8 news; shot 4-from-a-disk
close_app
pkill -f /Volumes/Slapfold; sleep 1
hdiutil detach -quiet -force /Volumes/Slapfold

echo "-- a real update"
open_app
waitfor 8 news; check "it says there is a newer version" $?
$hand click $((bx - 75)) $by
sleep 0.5
no_news; check "Later hides it" $?
close_app
open_app
waitfor 8 news; check "until the app is opened again" $?
waitfor 10 player > /dev/null
old_player=$(player) old_window=$(window)
echo "  player $old_player, window $old_window"
$hand click $bx $by
sleep 1.8
shot 5-downloading
waitfor 30 is 0.1.1; check "the new version is in place" $?
codesign --verify --deep $app; check "and it is whole" $?
other_window() { local w; w=$(window) && [ "$w" != "$old_window" ] && [ "$(wc -w <<< "$w")" -eq 1 ]; }
waitfor 15 other_window; check "it opened again by itself" $?
other_player() { local p; p=$(player) && [ "$p" != "$old_player" ] && [ "$(wc -w <<< "$p")" -eq 1 ]; }
waitfor 15 other_player; check "the stickers are moved by the new version now" $?
[ "$before" = "$($exe list)" ] && [ -e ~/Desktop/Cats/Icon$'\r' ] && [ -e ~/Desktop/Taxes/Icon$'\r' ]
check "the list and the stickers are still there" $?
find_button
sleep 3
shot 6-updated
no_news; check "and there is nothing newer" $?
echo "  player $(player), window $(window)"
close_app
$exe undo ~/Desktop/Cats && $exe undo ~/Desktop/Taxes && [ -z "$(ls -A ~/Desktop/Cats ~/Desktop/Taxes | grep Icon)" ]
check "undo still works" $?

echo "--- server"; cut -c1-160 out/server.log
((failed == 0)) || { echo "$failed failed"; exit 1; }
