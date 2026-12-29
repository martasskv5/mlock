#!/bin/sh
# Usage: nested-test.sh [lock|greeter] [Hyprland|niri] [CONFIG]
# Tests locking and unlocking, or a greetd login against a mock, inside a nested compositor window.
# The nested compositor gets a private XDG_RUNTIME_DIR, so the running session cannot be locked.
set -eu
cd "$(dirname "$0")/.."
scenario=${1:-lock}
compositor=${2:-Hyprland}
export MLOCK_TEST_CONFIG=${3:+$(realpath "$3")}

cargo build -q -p mlock --example nested_e2e
binary=$PWD/target/debug/examples/nested_e2e

case ${WAYLAND_DISPLAY:?run this from a Wayland session} in
/*) parent=$WAYLAND_DISPLAY ;;
*) parent=$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY ;;
esac
# Short on purpose: Unix socket paths are limited to 108 bytes.
dir=$(mktemp -d /tmp/mlk.XXXX)
trap 'rm -rf "$dir"' EXIT
chmod 700 "$dir"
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
cat >"$dir/run.sh" <<EOF
#!/bin/sh
$prepare
status=0
WAYLAND_DEBUG=client "$binary" $scenario "\$MLOCK_TEST_CONFIG" >"$dir/out" 2>"$dir/wire" || status=\$?
echo "\$status" >"$dir/status"
$quit
EOF
chmod +x "$dir/run.sh"

env -u DISPLAY -u NIRI_SOCKET -u HYPRLAND_INSTANCE_SIGNATURE XDG_RUNTIME_DIR="$dir" WAYLAND_DISPLAY="$parent" \
    timeout 50 "$compositor" -c "$config" >"$dir/log" 2>&1 || true

cat "$dir/out" 2>/dev/null || true
if [ "$(cat "$dir/status" 2>/dev/null)" != 0 ]; then
    echo "FAILED"
    tail -n 20 "$dir/log"
    grep -v '^\[' "$dir/wire" | tail -n 20 || true
    exit 1
fi

if [ "$scenario" != lock ]; then
    echo "PASSED $scenario on $compositor"
    exit
fi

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
