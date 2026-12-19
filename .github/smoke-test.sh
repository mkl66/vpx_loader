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
cat > vpx <<'V'
#!/usr/bin/env bash
# Reports in the log like VPX and shows a window
echo "$@" > "$(dirname "$0")/arguments.txt"
(sleep 2; echo '2026-01-01 00:00:00.000 INFO [1] [Player::Player@1] Startup done' >> "$(dirname "$0")/prefs/vpinball.log") &
exec xterm -T Table -geometry 60x20+50+50 -e sleep 6
V
chmod +x vpx
cat > cfg/config.json <<J
{"german": false, "vpx_exe": "$here/vpx", "table_folders": ["$here/tables"], "last_table": "$here/tables/Alpha (Bally 1975)/Alpha (Bally 1975).vpx", "last_playlist": "All"}
J
printf '[Player]\nPlayfieldWndX = 100\nPlayfieldWndY = 20\nPlayfieldWidth = 540\nPlayfieldHeight = 960\n' > prefs/VPinballX.ini

export DISPLAY=:97 LIBGL_ALWAYS_SOFTWARE=1
Xvfb :97 -screen 0 1280x1024x24 +extension GLX > xvfb.log 2>&1 & xvfb=$!
sleep 2
openbox > openbox.log 2>&1 & wm=$!
sleep 1
../target/release/vpx_loader --config-dir cfg --prefs prefs > loader.log 2>&1 & pid=$!
trap 'kill $pid $wm $xvfb 2> /dev/null || true' EXIT

fail() { echo "ERROR: $1"; import -window root error.png || true; cat loader.log cfg/config.json; xdotool search --onlyvisible --name . getwindowname %@ || true; exit 1; }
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
wait_for "The loaded table comes to the front" '[ "$(xdotool getactivewindow getwindowname 2> /dev/null)" = Table ]'
import -window root launched.png
wait_for "Afterwards the loader is in front again" '[ "$(xdotool getactivewindow 2> /dev/null)" = "$win" ]'
kill -0 $pid || fail "The program is no longer running"
