#!/bin/sh
# Usage: nested-test.sh [lock|greeter] [Hyprland|niri] [CONFIG]
# Tests locking and unlocking, or a greetd login against a mock, inside an invisible nested compositor.
# The nested compositor gets a private XDG_RUNTIME_DIR, so the running session cannot be locked.
set -eu
cd "$(dirname "$0")/.."
scenario=${1:-lock}
compositor=${2:-Hyprland}
export MLOCK_TEST_CONFIG=${3:+$(realpath "$3")}

cargo build -q -p mlock --example nested_e2e
binary=$PWD/target/debug/examples/nested_e2e

# Short on purpose: Unix socket paths are limited to 108 bytes.
dir=$(mktemp -d /tmp/mlk.XXXX)
chmod 700 "$dir"
parents=
trap 'exit 1' HUP INT TERM
trap 'for pid in $parents; do kill "$pid" || true; done; wait; rm -rf "$dir"' EXIT
# An invisible parent: a desktop may slow windows that are off-screen down to one frame per second, and
# shortcuts pressed while the window has focus would mix with what the test types.
XDG_RUNTIME_DIR=$dir weston --backend=headless --renderer=gl --refresh-rate=60000 \
    --width=1280 --height=800 --socket=parent --no-config --idle-time=0 >"$dir/weston" 2>&1 &
parents=$!
wait_for() {
    for _ in $(seq 50); do
        [ -S "$1" ] && return
        sleep 0.1
    done
    echo "FAILED: no $1" >&2
    tail -n 20 "$dir/weston" "$dir/n/log" >&2 || true
    exit 1
}
wait_for "$dir/parent"
parent=$dir/parent
if [ "$compositor" = Hyprland ]; then
    # It cannot run inside weston, but inside a niri that does.
    mkdir -m 700 "$dir/n"
    echo 'hotkey-overlay { skip-at-startup; }' >"$dir/n/config.kdl"
    env -u DISPLAY -u NIRI_SOCKET -u DBUS_SESSION_BUS_ADDRESS XDG_RUNTIME_DIR="$dir/n" \
        WAYLAND_DISPLAY="$parent" niri -c "$dir/n/config.kdl" >"$dir/n/log" 2>&1 &
    parents="$! $parents"
    wait_for "$dir/n/wayland-1"
    parent=$dir/n/wayland-1
fi
case $compositor in
Hyprland)
    config=$dir/hyprland.lua
    quit="hyprctl dispatch 'hl.dsp.exit()'"
    prepare="hyprctl output create wayland; sleep 0.5"
    outputs=2
    cat >"$config" <<EOF
hl.config({
    misc = { disable_hyprland_logo = true },
    ecosystem = { no_update_news = true, no_donation_nag = true },
})
hl.on("hyprland.start", function() hl.exec_cmd("$dir/run.sh") end)
EOF
    ;;
niri)
    config=$dir/niri.kdl
    quit="niri msg action quit --skip-confirmation"
    prepare=:
    outputs=1
    cat >"$config" <<EOF
hotkey-overlay { skip-at-startup; }
spawn-at-startup "$dir/run.sh"
EOF
    ;;
*)
    echo "unknown compositor: $compositor" >&2
    exit 2
    ;;
esac
# Stands in for the real one, so that no player of the running session is touched.
mkdir "$dir/bin"
cat >"$dir/bin/playerctl" <<EOF
#!/bin/sh
echo "\$*" >>"$dir/playerctl.log"
case "\$*" in *--follow*) ;; *) exit ;; esac
printf 'Playing\\037test\\03765000000\\037260000000\\037\\037Song\\037Band\\036\\n'
exec sleep 60
EOF
chmod +x "$dir/bin/playerctl"
cat >"$dir/run.sh" <<EOF
#!/bin/sh
export PATH="$dir/bin:\$PATH"
$prepare
status=0
RUST_LOG=mlock=info WAYLAND_DEBUG=client "$binary" $scenario "\$MLOCK_TEST_CONFIG" >"$dir/out" 2>"$dir/wire" || status=\$?
if [ $scenario = greeter ] && [ \$status = 0 ]; then
    rm "$dir/greetd.sock"
    "$binary" relogin "\$MLOCK_TEST_CONFIG" >>"$dir/out" 2>>"$dir/wire" || status=\$?
fi
echo "\$status" >"$dir/status"
$quit
EOF
chmod +x "$dir/run.sh"

env -u DISPLAY -u NIRI_SOCKET -u HYPRLAND_INSTANCE_SIGNATURE \
    -u DBUS_SESSION_BUS_ADDRESS XDG_RUNTIME_DIR="$dir" XDG_STATE_HOME="$dir/state" WAYLAND_DISPLAY="$parent" \
    timeout 50 "$compositor" -c "$config" >"$dir/log" 2>&1 || true

cat "$dir/out" 2>/dev/null || true
if [ "$(cat "$dir/status" 2>/dev/null)" != 0 ]; then
    echo "FAILED"
    tail -n 20 "$dir/log"
    grep -v '^\[' "$dir/wire" | tail -n 20 || true
    exit 1
fi

grep "chose " "$dir/wire" || { echo "FAILED: the popover did nothing"; exit 1; }

expected="choice = "
[ "$scenario" = greeter ] && expected="user = "
cat "$dir/state/mlock/state.toml"
grep -q "$expected" "$dir/state/mlock/state.toml" || { echo "FAILED: the choice was not saved"; exit 1; }

if [ "$scenario" != lock ]; then
    echo "PASSED $scenario on $compositor"
    exit
fi

grep -x -- "--player test play-pause" "$dir/playerctl.log" || { echo "FAILED: the music button did nothing"; exit 1; }

# The protocol contract: one unlock, followed by a sync, and never a bare destroy.
after=$(grep -A1 'ext_session_lock_v1[#@][0-9]*\.unlock_and_destroy' "$dir/wire")
echo "$after"
[ "$(echo "$after" | grep -c unlock_and_destroy)" = 1 ]
echo "$after" | tail -n 1 | grep -q 'wl_display[#@]1\.sync'
# "[discarded]" marks requests the client library dropped because the object was already gone.
if grep -v discarded "$dir/wire" | grep -q 'ext_session_lock_v1[#@][0-9]*\.destroy'; then
    echo "FAILED: the lock was destroyed without unlocking"
    exit 1
fi
surfaces=$(grep -c 'ext_session_lock_v1[#@][0-9]*\.get_lock_surface' "$dir/wire")
if [ "$surfaces" != "$outputs" ]; then
    echo "FAILED: $surfaces lock surfaces for $outputs outputs"
    exit 1
fi
echo "PASSED $scenario on $compositor with $outputs output(s)"
