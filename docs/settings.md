# Settings popover

Click the gear or press `Ctrl+,`. Arrow keys or `Tab` move, `Enter` activates, `Escape` closes.
Typing still goes to the password field while it is open.

- The greeter offers the users with a UID from 1000 to 60000 and the installed sessions of
  `/usr/share/wayland-sessions` and `/usr/share/xsessions`. X11 sessions show only if `startx`
  (`greeter.x11_wrapper`) is installed. The last user and session are preselected; they are kept in
  `/var/lib/mlock/state.toml`. `Escape` in the empty password field lets you type another name.
- The lockscreen offers the backgrounds, the keyboard layouts and the `lock.power_actions`. A
  background picked there is kept in `~/.local/state/mlock/state.toml` until you pick another one or
  change `[background]` or the theme.
  Layouts appear if there is more than one and the compositor is Hyprland or niri. Only `suspend`
  is enabled by default, because these actions need no password; `reboot` and `poweroff` must be
  pressed twice.
