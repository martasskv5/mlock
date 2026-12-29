# mlock

A Wayland lockscreen (`ext-session-lock-v1`) and `greetd` greeter in one binary, drawn by one Vulkan
renderer and styled by the same files in `/etc/mlock`.

## Try it safely

```sh
cargo run --release -- --preview           # the lockscreen in a window
cargo run --release -- --preview greeter   # the greeter in a window
```

The preview locks nothing and never talks to PAM or greetd. Its password is `mlock`; anything else
shows the error state. Style it with `--config PATH`.

`scripts/nested-test.sh lock` checks real locking and unlocking, and `scripts/nested-test.sh greeter`
a login through a mock greetd. Both run inside a nested Hyprland window (append `niri` to use an
invisible niri, which needs `weston`) that has no access to your session.

## Install

```sh
cargo build --release
sudo install -Dm755 target/release/mlock /usr/local/bin/mlock
sudo install -Dm644 dist/pam.d/mlock /etc/pam.d/mlock
sudo install -Dm644 -t /etc/mlock dist/config.toml dist/theme.toml
sudo install -Dm644 -t /etc/mlock/themes dist/themes/*.toml
sudo install -Dm644 dist/tmpfiles.d/mlock.conf /etc/tmpfiles.d/mlock.conf
sudo systemd-tmpfiles --create /etc/tmpfiles.d/mlock.conf
```

`mlock --lock` refuses to lock while `/etc/pam.d/mlock` is missing.

## First real lock

Start on a spare TTY, where only a throwaway compositor gets locked:

1. `cargo build --release`, then press `Ctrl+Alt+F3` and log in.
2. Run `scripts/tty-lock-test.sh` from this repository and unlock with your password.

It uses your real password and monitors, cannot reach the desktop session, needs nothing installed,
and ends by itself after two minutes. `Ctrl+Alt+F1` returns to the desktop at any time.

Then lock the desktop itself. Install as above and prepare the way out first:

1. Press `Ctrl+Alt+F3`, log in on that TTY, and stay logged in. `Ctrl+Alt+F1` or `F2` brings you
   back to the desktop. If this does not work, stop here.
2. Save your work, then run `mlock --lock` in a desktop terminal.
3. Enter a wrong password once, then the right one. Three wrong ones trigger `pam_faillock`, which
   refuses even the right password for ten minutes; `faillock --user "$USER" --reset` on the TTY
   clears it.

If you cannot unlock, switch to the TTY:

- `loginctl list-sessions`, then `loginctl terminate-session <ID>` ends the desktop session.
  Unsaved work is lost.
- `pkill mlock` does **not** unlock. By design the compositor keeps the session locked when the
  lockscreen dies. niri lets a new lockscreen take over; Hyprland does so only with
  `misc:allow_session_lock_restore` enabled beforehand. To start one from the TTY:
  `WAYLAND_DISPLAY=wayland-1 mlock --lock`.

## Replace SDDM with greetd

Do this only after the preview and `mlock --lock` work for you.

```sh
sudo pacman -S --needed greetd cage
```

`/etc/greetd/config.toml`:

```toml
[terminal]
vt = 1

[default_session]
command = "cage -s -m last -- /usr/local/bin/mlock --greeter"
user = "greeter"
```

`-m last` keeps the greeter on one monitor; by default cage stretches its window over all of them.
The session started after login is `greeter.command` in `/etc/mlock/config.toml`, unless you pick
another one in the settings popover.

Test greetd while SDDM stays the default:

1. Log in on TTY 3 (`Ctrl+Alt+F3`) and stay logged in.
2. From there: `sudo systemctl stop sddm && sudo systemctl start greetd`. This ends the desktop
   session.
3. Log in through mlock. If anything fails, return to TTY 3 and run
   `sudo systemctl stop greetd && sudo systemctl start sddm`. A reboot also brings SDDM back.

Once that works, make it permanent:

```sh
sudo systemctl disable sddm.service && sudo systemctl enable greetd.service
```

To go back, from any TTY or SSH:

```sh
sudo systemctl disable greetd.service && sudo systemctl enable sddm.service && sudo reboot
```

## Lock before sleep

`mlock --lock --daemonize` returns once the screen is locked, or fails if it cannot be. So this never
shows the desktop after waking up:

```sh
mlock --lock --daemonize && systemctl suspend
```

To cover every way of going to sleep, such as closing the lid, let something hold the sleep back until
that command is done. `swayidle -w` does:

```sh
swayidle -w before-sleep 'pidof mlock || mlock --lock --daemonize'
```

hypridle does not wait for its `before_sleep_cmd`. It waits for the lock itself with `inhibit_sleep = 3`,
but only on Hyprland.

## Configuration

- [Making a theme](docs/themes.md): a guide, with examples and how to switch themes by script
- [Configuration reference](docs/configuration.md): every file and option

In short: `~/.config/mlock/config.toml` includes `theme.toml`, which names one file of `themes/`. The
greeter reads the same files in `/etc/mlock` only.

```sh
echo 'include = ["themes/pixie.toml"]' > ~/.config/mlock/theme.toml
```

## Settings popover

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

## Source

- `crates/core`: config, widgets, UI state machine, layout, springs, secret buffer
- `crates/render`: the wgpu (Vulkan) renderer
- `crates/auth`: `AuthBackend` with the PAM and greetd implementations
- `crates/app`: CLI, Wayland client, preview
