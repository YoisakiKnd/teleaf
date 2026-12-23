#!/usr/bin/env bash
# Run only inside a private X server; never split or focus the user's workspace.
set -euo pipefail
binary=$(realpath "$1")
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export HOME="$work" XDG_CONFIG_HOME="$work/config" XDG_CACHE_HOME="$work/cache"
export TG_DATA_DIR="$work/account" GDK_BACKEND=x11 GSK_RENDERER=cairo
unset I3SOCK SWAYSOCK
xvfb-run -a -s '-screen 0 1200x900x24' dbus-run-session -- bash -seu -- "$binary" <<'SMOKE'
set -o pipefail
printf '# i3 config file (v4)
font pango:monospace 10
focus_follows_mouse no
default_border none
' > "$HOME/i3.conf"
i3 -c "$HOME/i3.conf" &
for _ in {1..50}; do
    if i3-msg -t get_version >/dev/null 2>&1; then break; fi
    sleep .1
done
i3-msg -t get_version
"$1" --demo > "$HOME/gui.log" 2>&1 &
pid=$!
trap 'cat "$HOME/gui.log"; kill "$pid" 2>/dev/null || true' EXIT
win=$(timeout 20 xdotool search --sync --onlyvisible --limit 1 --all --pid "$pid" --name '^Teleaf$')
# Wait for the actual client geometry, not the WM container or a fixed delay.
wait_size() {
    for _ in {1..80}; do
        read -r width height < <(xdotool getwindowgeometry --shell "$win" | awk -F= '/^WIDTH=/{w=$2} /^HEIGHT=/{print w,$2}')
        if (( width >= $1 && width <= $2 && height >= $3 && height <= $4 )); then
            echo "Teleaf: $width x $height"
            return
        fi
        sleep .1
    done
    echo "Unexpected tile: $width x $height" >&2
    exit 1
}
wait_size 1100 1200 800 900
i3-msg "[id=$win] focus; split h"
xterm -title sibling &
right=$!
wait_size 540 630 800 900
i3-msg "[id=$win] focus; split v"
xterm -title below &
below=$!
wait_size 540 630 390 480
i3-msg "[id=$win] focus"
xdotool key ctrl+k Escape ctrl+comma Escape
kill "$below" "$right"
wait_size 1100 1200 800 900
kill -0 "$pid"
if grep -Eq 'panicked at|Gtk-CRITICAL' "$HOME/gui.log"; then exit 1; fi
SMOKE
