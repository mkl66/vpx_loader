#!/usr/bin/env bash
# Starts the finished loader on a virtual screen, browses with the right shift key and launches a table with a fake VPX.
# Everything goes into the folder "smoke-test".
set -euo pipefail
cd "$(dirname "$0")/.."
rm -rf smoke-test && mkdir -p smoke-test/{cfg,prefs} && cd smoke-test
here=$PWD
for n in "Alpha (Bally 1975)" "Beta (Stern 1980)" "Gamma (Original 2020)"; do
  mkdir -p "tables/$n/medias"
  : > "tables/$n/$n.vpx"
  ffmpeg -v error -f lavfi -i "testsrc2=s=540x960:d=2:r=30" -vf "hue=h=${#n}*9" -pix_fmt yuv420p "tables/$n/medias/(Playfield) $n.mp4" < /dev/null
done
# A loading video in a colour of its own
ffmpeg -v error -f lavfi -i "color=c=magenta:s=540x960:d=2:r=30" -pix_fmt yuv420p "tables/Beta (Stern 1980)/medias/(Loading) Beta (Stern 1980).mp4" < /dev/null
cat > vpx <<'V'
#!/usr/bin/env bash
# Reports in the log like VPX and shows a window
echo "$@" > "$(dirname "$0")/arguments.txt"
echo "$SDL_VIDEO_DRIVER" > "$(dirname "$0")/driver.txt"
(sleep 6; echo '2026-01-01 00:00:00.000 INFO [1] [Player::Player@1] Startup done' >> "$(dirname "$0")/prefs/vpinball.log") &
# Full screen and with the focus, which window managers put above everything else
exec xterm -fullscreen -T "Visual Pinball Player" -e sleep 25
V
chmod +x vpx
cat > cfg/config.json <<J
{"german": false, "vpx_exe": "$here/vpx", "table_folders": ["$here/tables"], "last_table": "$here/tables/Alpha (Bally 1975)/Alpha (Bally 1975).vpx", "last_playlist": "All", "capture_secs": 5}
J
printf '[Player]\nPlayfieldWndX = 100\nPlayfieldWndY = 20\nPlayfieldWidth = 540\nPlayfieldHeight = 960\n' > prefs/VPinballX.ini

export DISPLAY=:97 LIBGL_ALWAYS_SOFTWARE=1
Xvfb :97 -screen 0 1280x1024x24 +extension GLX > xvfb.log 2>&1 & xvfb=$!
sleep 2
openbox > openbox.log 2>&1 & wm=$!
# Like XWayland, a compositor gives each window a picture of its own
xcompmgr > xcompmgr.log 2>&1 & cm=$!
sleep 1
../target/release/vpx_loader --config-dir cfg --prefs prefs > loader.log 2>&1 & pid=$!
trap 'kill $pid $cm $wm $xvfb 2> /dev/null || true' EXIT

fail() { echo "ERROR: $1"; import -window root error.png || true; cat loader.log cfg/config.json; xdotool search --onlyvisible --name . getwindowname %@ || true; xprop -id "$(xdotool getactivewindow)" | grep -E "^(_NET_)?WM_(NAME|PID|CLASS)" || true; exit 1; }
wait_for() { for _ in $(seq 60); do if eval "$2"; then echo "ok: $1"; return; fi; sleep 0.25; done; fail "$1"; }

wait_for "The window is there" 'xdotool search --onlyvisible --name "^VPX Loader$" > /dev/null'
win=$(xdotool search --onlyvisible --name '^VPX Loader$' | head -n 1)
wait_for "The window is in place" '[ "$(xdotool getwindowgeometry --shell "$win" | grep -E "^(X|Y|WIDTH|HEIGHT)=" | tr "\n" " ")" = "X=100 Y=20 WIDTH=540 HEIGHT=960 " ]'
wait_for "The window has the keyboard" '[ "$(xdotool getactivewindow)" = "$win" ]'
sleep 3
import -window root start.png
sleep 0.7
import -window root start2.png
! cmp -s start.png start2.png || fail "The video does not move"
echo "ok: The video is running"
# As a key code, because for "Shift_R" xdotool presses the left shift key as well
xdotool keydown 62; sleep 0.2; xdotool keyup 62
wait_for "The right shift key browses" 'grep -q "\"last_table\".*Beta" cfg/config.json'
import -window root browsed.png
xdotool keydown Return; sleep 0.2; xdotool keyup Return
wait_for "VPX starts with the table" 'grep -q -- "-Play .*Beta (Stern 1980).vpx" arguments.txt 2> /dev/null'
[ "$(cat driver.txt)" = "x11,wayland" ] || fail "VPX does not start on X11"
wait_for "The window of VPX is there" 'xdotool search --onlyvisible --name "^Visual Pinball Player$" > /dev/null'
sleep 2
import -window root loading.png
pixel() { import -window root -crop 1x1+370+500 -depth 8 txt:- | grep -oiE '#[0-9A-F]{6}' | head -n 1; }
wait_for "The loading video lies in front of VPX" '[[ "$(pixel)" =~ ^#F[0-9A-F]0[0-9A-F]F[0-9A-F]$ ]]'
! grep -q "Startup done" prefs/vpinball.log 2> /dev/null || fail "The check of the loading video came too late"
wait_for "The loaded table comes to the front" '[ "$(xdotool getactivewindow getwindowname 2> /dev/null)" = "Visual Pinball Player" ]'
import -window root launched.png
wait_for "VPX covers the loader" '[ "$(pixel)" = "#FFFFFF" ]'
# Record the playfield with F10
media="tables/Beta (Stern 1980)/medias"
rm "$media/(Playfield) Beta (Stern 1980).mp4"
xdotool keydown F10; sleep 0.2; xdotool keyup F10
wait_for "F10 opens the capture window" '[ "$(xdotool getactivewindow getwindowname 2> /dev/null)" = "VPX Loader Capture" ]'
sleep 3
import -window root capture.png
xdotool keydown Return; sleep 0.2; xdotool keyup Return
wait_for "The display of the recording is there" 'xdotool search --onlyvisible --name "^VPX Loader Recording$" > /dev/null'
sleep 1
import -window root recording.png
corner() { convert "$1" -crop 1x1+505+48 -depth 8 txt:- | grep -oiE '#[0-9A-F]{6}' | head -n 1; }
[ "$(corner recording.png)" = "#121216" ] || fail "The display is not in front of VPX: $(corner recording.png)"
[ "$(xdotool getactivewindow getwindowname)" = "Visual Pinball Player" ] || fail "The display took the keyboard"
wait_for "The recording is in the media folder" '[ -s "$media/(Playfield) Beta (Stern 1980).mp4" ]'
ffprobe -v error -show_entries stream=width,height,duration -of csv=p=0 "$media/(Playfield) Beta (Stern 1980).mp4"
ffmpeg -v error -i "$media/(Playfield) Beta (Stern 1980).mp4" -ss 3 -frames:v 1 recorded.png < /dev/null
[[ "$(corner recorded.png)" =~ ^#F[0-9A-F]F[0-9A-F]F[0-9A-F]$ ]] || fail "The display got into the recording: $(corner recorded.png)"
[ "$(tail -c 18 "$media/(Playfield) Beta (Stern 1980).mp4")" = "vpx_loader:upright" ] || fail "The recording is not marked as upright"
sleep 1
import -window root saved.png
wait_for "VPX has the keyboard again" '[ "$(xdotool getactivewindow getwindowname 2> /dev/null)" = "Visual Pinball Player" ]'
wait_for "Afterwards the loader is in front again" '[ "$(xdotool getactivewindow 2> /dev/null)" = "$win" ]'
kill -0 $pid || fail "The program is no longer running"
