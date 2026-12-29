#!/bin/sh
# Real lock with your real password and monitors, without touching the desktop session.
#
# Run it from a text login on another TTY (Ctrl+Alt+F3). It starts a throwaway Hyprland there,
# locks only that, and ends after the unlock, or after two minutes at the latest.
# Needs no installation: it uses the release build and the system's `login` PAM service, which is
# also what dist/pam.d/mlock includes.
set -eu
cd "$(dirname "$0")/.."
binary=$PWD/target/release/mlock

if [ -n "${WAYLAND_DISPLAY:-}${DISPLAY:-}" ]; then
    echo "This is a desktop terminal. Run it from a TTY login: Ctrl+Alt+F3." >&2
    exit 1
fi
[ -x "$binary" ] || { echo "Run 'cargo build --release' first." >&2; exit 1; }

# A private runtime directory: the desktop's sockets are not reachable from in here.
dir=$(mktemp -d /tmp/mlk.XXXX)
trap 'rm -rf "$dir"' EXIT
chmod 700 "$dir"
printf '[lock]\npam_service = "login"\n' >"$dir/mlock.toml"
cat >"$dir/hyprland.lua" <<EOF
hl.config({
    misc = { disable_hyprland_logo = true },
    ecosystem = { no_update_news = true, no_donation_nag = true },
})
hl.on("hyprland.start", function() hl.exec_cmd("$dir/run.sh") end)
EOF
cat >"$dir/run.sh" <<EOF
#!/bin/sh
status=0
"$binary" --lock --config "$dir/mlock.toml" >"$dir/out" 2>&1 || status=\$?
echo "\$status" >"$dir/status"
hyprctl dispatch 'hl.dsp.exit()'
EOF
chmod +x "$dir/run.sh"

# HYPRLAND_NO_SD_VARS: do not push this instance's variables into the systemd user session.
env -u DBUS_SESSION_BUS_ADDRESS -u HYPRLAND_INSTANCE_SIGNATURE \
    XDG_RUNTIME_DIR="$dir" HYPRLAND_NO_SD_VARS=1 \
    timeout --foreground -k 5 120 Hyprland -c "$dir/hyprland.lua" >"$dir/log" 2>&1 || true

cat "$dir/out" 2>/dev/null || true
case $(cat "$dir/status" 2>/dev/null) in
0) echo "PASSED: locked and unlocked with your password" ;;
"")
    echo "ENDED without an unlock (two-minute limit, or Hyprland did not start):"
    tail -n 15 "$dir/log"
    exit 1
    ;;
*) echo "FAILED: mlock reported the error above"; exit 1 ;;
esac
