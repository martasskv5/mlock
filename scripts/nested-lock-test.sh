#!/bin/sh
# Tests locking and unlocking end to end inside a nested niri window.
# The nested compositor gets a private XDG_RUNTIME_DIR, so the running session cannot be locked.
set -eu
cd "$(dirname "$0")/.."

cargo build -q -p mlock --example nested_lock
binary=$PWD/target/debug/examples/nested_lock

case ${WAYLAND_DISPLAY:?run this from a Wayland session} in
/*) parent=$WAYLAND_DISPLAY ;;
*) parent=$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY ;;
esac
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
chmod 700 "$dir"
cat >"$dir/niri.kdl" <<'KDL'
hotkey-overlay { skip-at-startup; }
KDL
cat >"$dir/run.sh" <<EOF
#!/bin/sh
status=0
WAYLAND_DEBUG=client "$binary" >"$dir/out" 2>"$dir/wire" || status=\$?
echo "\$status" >"$dir/status"
niri msg action quit --skip-confirmation
EOF
chmod +x "$dir/run.sh"

env -u DISPLAY -u NIRI_SOCKET XDG_RUNTIME_DIR="$dir" WAYLAND_DISPLAY="$parent" \
    timeout 50 niri -c "$dir/niri.kdl" -- "$dir/run.sh" >"$dir/niri.log" 2>&1 || true

cat "$dir/out" 2>/dev/null || true
if [ "$(cat "$dir/status" 2>/dev/null)" != 0 ]; then
    echo "FAILED"
    tail -n 20 "$dir/niri.log"
    grep -v '^\[' "$dir/wire" | tail -n 20 || true
    exit 1
fi

# The protocol contract: one unlock, followed by a sync, and never a bare destroy.
after=$(grep -A1 'ext_session_lock_v1[#@][0-9]*\.unlock_and_destroy' "$dir/wire")
echo "$after"
[ "$(echo "$after" | grep -c unlock_and_destroy)" = 1 ]
echo "$after" | tail -n 1 | grep -q 'wl_display[#@]1\.sync'
if grep -q 'ext_session_lock_v1[#@][0-9]*\.destroy' "$dir/wire"; then
    echo "FAILED: the lock was destroyed without unlocking"
    exit 1
fi
echo "PASSED"
