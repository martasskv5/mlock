# The first real lock

Try it where a mistake costs nothing, and only then on your desktop.

## On a spare TTY

Here only a throwaway compositor gets locked:

1. `cargo build --release`, then press `Ctrl+Alt+F3` and log in.
2. Run `scripts/tty-lock-test.sh` from this repository and unlock with your password.

It uses your real password and monitors, cannot reach the desktop session, needs nothing installed,
and ends by itself after two minutes. `Ctrl+Alt+F1` returns to the desktop at any time.

## On the desktop

[Install mlock](install.md) and prepare the way out first:

1. Press `Ctrl+Alt+F3`, log in on that TTY, and stay logged in. `Ctrl+Alt+F1` or `F2` brings you
   back to the desktop. If this does not work, stop here.
2. Save your work, then run `mlock --lock` in a desktop terminal.
3. Enter a wrong password once, then the right one. Three wrong ones trigger `pam_faillock`, which
   refuses even the right password for ten minutes; `faillock --user "$USER" --reset` on the TTY
   clears it.

## If you cannot unlock

Switch to the TTY:

- `loginctl list-sessions`, then `loginctl terminate-session <ID>` ends the desktop session.
  Unsaved work is lost.
- `pkill mlock` does **not** unlock. By design the compositor keeps the session locked when the
  lockscreen dies. niri lets a new lockscreen take over; Hyprland does so only with
  `misc:allow_session_lock_restore` enabled beforehand. To start one from the TTY:
  `WAYLAND_DISPLAY=wayland-1 mlock --lock`.
