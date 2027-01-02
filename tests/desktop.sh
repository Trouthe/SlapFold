#!/bin/zsh
# Uses Slapfold on a real Mac desktop, and looks at the screen.
# Meant for a build machine. It installs the app, makes a folder on the desktop and allows the app to ask Finder.
root=${0:A:h:h}; out=$root/out; mkdir -p $out; failed=0
app=/Applications/Slapfold.app; exe=$app/Contents/MacOS/slapfold; data="$HOME/Library/Application Support/Slapfold"
check() { if [[ $2 == 0 ]]; then echo "ok    $1"; else echo "FAIL  $1"; failed=1; fi }
waitfor() { local end=$((SECONDS + $1)); shift; while ((SECONDS < end)); do "$@" && return 0; sleep 0.3; done; return 1 }
save() { screencapture -x $out/$1.png || echo "  (no screenshot of $1)" }
has() { xattr $1 2>/dev/null | grep -q FinderInfo && [[ -e $1/Icon$'\r' ]] }
wipe() { rm -f $1/Icon$'\r'; xattr -d com.apple.FinderInfo $1 2>/dev/null }

sw_vers -productVersion; uname -m
ditto $1 $app
# The question macOS asks about Finder can't be clicked here, so the answer is written down first.
now=$(date +%s)
sqlite3 "$HOME/Library/Application Support/com.apple.TCC/TCC.db" "INSERT OR REPLACE INTO access (service, client, client_type, auth_value, auth_reason, auth_version, indirect_object_identifier_type, indirect_object_identifier, flags, last_modified) VALUES ('kTCCServiceAppleEvents', 'io.github.trouthe.slapfold', 0, 2, 3, 1, 0, 'com.apple.finder', 0, $now);" || echo "  (the answer couldn't be written)"

cats=~/Desktop/Cats; mkdir -p $cats
$exe set $root/src-tauri/icons/icon.png $cats foil 24
check "a sticker goes on a folder" $?
has $cats; check "and it is there" $?

# Right-click a picture. The app isn't open yet.
cat > $out/click.swift <<'S'
import AppKit
// click menu X Y: right-clicks there.   click ask FILE: chooses our entry for that picture, as Finder would.
let a = CommandLine.arguments
_ = NSApplication.shared
if a[1] == "menu" {
    let p = CGPoint(x: Double(a[2])!, y: Double(a[3])!)
    for t in [CGEventType.mouseMoved, .rightMouseDown, .rightMouseUp] {
        CGEvent(mouseEventSource: nil, mouseType: t, mouseCursorPosition: p, mouseButton: .right)?.post(tap: .cghidEventTap)
        usleep(200_000)
    }
} else {
    NSUpdateDynamicServices()
    let board = NSPasteboard.withUniqueName()
    board.clearContents()
    board.writeObjects([NSURL(fileURLWithPath: a[2])])
    exit(NSPerformService("Make a folder sticker", board) ? 0 : 1)
}
S
swiftc -o $out/click $out/click.swift
/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f $app
/System/Library/CoreServices/pbs -update
cp $root/docs/hero.png ~/Desktop/Picture.png; sleep 2
at=$(osascript -e 'tell application "Finder" to get desktop position of file "Picture.png" of desktop'); echo "  the picture is at $at"
$out/click menu ${at%%,*} ${at##*, }; sleep 2; save mac-0-menu
osascript -e 'tell application "System Events" to key code 53'; sleep 1
waitfor 20 $out/click ask ~/Desktop/Picture.png; check "pictures offer to become a sticker" $?
waitfor 10 pgrep -qx slapfold; check "and the app opens" $?
pgrep -qx slapfold || { /System/Library/CoreServices/pbs -dump | grep -A12 slapfold; open -a $app ~/Desktop/Picture.png }
sleep 4; save mac-1-right-click
waitfor 10 test -s "$data/player.json"; cat "$data/player.json" 2>/dev/null; echo
ls ~/Library/LaunchAgents | grep -q slapfold; check "stickers will start at login" $?

# The moving sticker, without the window in the way
pkill -f "MacOS/slapfold$"
sleep 2; save mac-2-moving
pgrep -qf "slapfold --player"; check "the player carries on without the window" $?
at=$(osascript -e 'tell application "Finder" to get desktop position of folder "Cats" of desktop')
for n in 1 2; do screencapture -x -R $((${at%%,*} - 32)),$((${at##*, } - 32)),64,64 $out/$n.png; sips -s format bmp $out/$n.png --out $out/$n.bmp >/dev/null; sleep 0.7; done
! cmp -s $out/1.bmp $out/2.bmp; check "and the sticker moves" $?; rm -f $out/[12].(png|bmp)

# To macOS the player is Slapfold too, so it gets these requests and has to pass them on.
hidden() { [[ $(lsappinfo info -only ApplicationType $(lsappinfo find pid=$(pgrep -f "slapfold --player"))) == *BackgroundOnly* ]] }
windows() { pgrep -x slapfold | wc -l | tr -d ' ' }
$out/click ask ~/Desktop/Picture.png; waitfor 10 zsh -c '[[ $(pgrep -x slapfold | wc -l) -eq 2 ]]'
check "a right-click opens the window while stickers are moving" $?
sleep 3; save mac-3-right-click-again
hidden; check "only the window is in the Dock" $?
open -a $app; open -a $app ~/Desktop/Picture.png; $out/click ask ~/Desktop/Picture.png; sleep 3
[[ $(windows) -eq 2 ]]; check "asking again uses the same window" $?
hidden; check "and the Dock still has just that one" $?
pkill -f "MacOS/slapfold$"; sleep 1
open -a $app; waitfor 10 zsh -c '[[ $(pgrep -x slapfold | wc -l) -eq 2 ]]'; check "opening the app shows its window while stickers are moving" $?
pkill -f "MacOS/slapfold$"; sleep 1

wipe $cats; waitfor 25 has $cats; check "a wiped sticker comes back by itself" $?
wipe $cats; sleep 20; ! has $cats; check "but not when it goes twice, in case someone meant it" $?
waitfor 5 zsh -c '! pgrep -qf "slapfold --player"'; check "and then nothing moves on that folder either" $?
$exe set $root/src-tauri/icons/icon.png $cats foil 24
# The app would start the player now.
$exe --player >/dev/null 2>&1 & sleep 3
has $cats && pgrep -qf "slapfold --player"; check "until someone puts it on again" $?

$exe undo $cats; check "undo works" $?
[[ -z $(ls -A $cats) ]]; check "and leaves nothing behind" $?
waitfor 20 zsh -c '! pgrep -qf "slapfold --player"'; check "the player stops by itself when nothing is left" $?
rm -f $out/click $out/click.swift ~/Desktop/Picture.png; exit $failed
