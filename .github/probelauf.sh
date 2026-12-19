#!/usr/bin/env bash
# Startet den fertigen Loader auf einem virtuellen Bildschirm, blättert mit der rechten Umschalttaste und startet einen
# Tisch mit einem nachgestellten VPX. Alles liegt im Ordner "probelauf".
set -euo pipefail
cd "$(dirname "$0")/.."
rm -rf probelauf && mkdir -p probelauf/{cfg,prefs} && cd probelauf
here=$PWD
for n in "Alpha (Bally 1975)" "Beta (Stern 1980)" "Gamma (Original 2020)"; do
  mkdir -p "tables/$n/medias"
  : > "tables/$n/$n.vpx"
  ffmpeg -v error -f lavfi -i "testsrc2=s=540x960:d=2:r=30" -vf "hue=h=${#n}*9" -pix_fmt yuv420p "tables/$n/medias/(Playfield) $n.mp4" < /dev/null
done
cat > vpx <<'V'
#!/usr/bin/env bash
# Meldet sich wie VPX im Log und zeigt ein Fenster
echo "$@" > "$(dirname "$0")/argumente.txt"
(sleep 2; echo '2026-01-01 00:00:00.000 INFO [1] [Player::Player@1] Startup done' >> "$(dirname "$0")/prefs/vpinball.log") &
exec xterm -T Tisch -geometry 60x20+50+50 -e sleep 6
V
chmod +x vpx
cat > cfg/config.json <<J
{"german": true, "vpx_exe": "$here/vpx", "table_folders": ["$here/tables"], "last_table": "$here/tables/Alpha (Bally 1975)/Alpha (Bally 1975).vpx", "last_playlist": "All"}
J
printf '[Player]\nPlayfieldWndX = 100\nPlayfieldWndY = 20\nPlayfieldWidth = 540\nPlayfieldHeight = 960\n' > prefs/VPinballX.ini

export DISPLAY=:97 LIBGL_ALWAYS_SOFTWARE=1
Xvfb :97 -screen 0 1280x1024x24 +extension GLX > xvfb.log 2>&1 & xvfb=$!
sleep 2
openbox > openbox.log 2>&1 & wm=$!
sleep 1
../target/release/vpx_loader --config-dir cfg --prefs prefs > loader.log 2>&1 & pid=$!
trap 'kill $pid $wm $xvfb 2> /dev/null || true' EXIT

fail() { echo "FEHLER: $1"; import -window root fehler.png || true; cat loader.log cfg/config.json; xdotool search --onlyvisible --name . getwindowname %@ || true; exit 1; }
wait_for() { for _ in $(seq 60); do if eval "$2"; then echo "ok: $1"; return; fi; sleep 0.25; done; fail "$1"; }

wait_for "Fenster ist da" 'xdotool search --onlyvisible --name "^VPX Loader$" > /dev/null'
win=$(xdotool search --onlyvisible --name '^VPX Loader$' | head -n 1)
wait_for "Fenster liegt richtig" '[ "$(xdotool getwindowgeometry --shell "$win" | grep -E "^(X|Y|WIDTH|HEIGHT)=" | tr "\n" " ")" = "X=100 Y=20 WIDTH=540 HEIGHT=960 " ]'
wait_for "Fenster hat die Tastatur" '[ "$(xdotool getactivewindow)" = "$win" ]'
sleep 3
import -window root start.png
sleep 0.7
import -window root start2.png
! cmp -s start.png start2.png || fail "Das Video steht still"
echo "ok: Video läuft"
# Als Tastencode, denn bei "Shift_R" drückt xdotool die linke Umschalttaste gleich mit
xdotool keydown 62; sleep 0.2; xdotool keyup 62
wait_for "Rechte Umschalttaste blättert" 'grep -q "\"last_table\".*Beta" cfg/config.json'
import -window root geblaettert.png
xdotool keydown Return; sleep 0.2; xdotool keyup Return
wait_for "VPX startet mit dem Tisch" 'grep -q -- "-Play .*Beta (Stern 1980).vpx" argumente.txt 2> /dev/null'
wait_for "Der geladene Tisch kommt nach vorn" '[ "$(xdotool getactivewindow getwindowname 2> /dev/null)" = Tisch ]'
import -window root gestartet.png
wait_for "Danach ist der Loader wieder vorn" '[ "$(xdotool getactivewindow 2> /dev/null)" = "$win" ]'
kill -0 $pid || fail "Programm läuft nicht mehr"
