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

## Configuration

| File | Contents |
| --- | --- |
| [config.toml](dist/config.toml) | The lockscreen and the greeter |
| [theme.toml](dist/theme.toml) | One line that names the theme in use |
| [themes/default.toml](dist/themes/default.toml) | A theme: background, palette, animations and widgets |
| [themes/pixie.toml](dist/themes/pixie.toml) | Another one, after a hyprlock theme |

They list every option with its default. The files find each other through `include`: `config.toml`
includes `theme.toml`, which includes the theme. An including file wins over what it includes. A theme
can include others too, for example to share a palette. A misspelled option makes the preview fail
with the line number; the lockscreen and the greeter leave that file out, log the mistake and use the
rest.

To make a theme, copy `themes/default.toml` and keep what you change. To switch, from a script too,
write `theme.toml` anew; the next lock uses it:

```sh
echo 'include = ["themes/pixie.toml"]' > ~/.config/mlock/theme.toml
```

A big clock in the top left corner with the date below it, for example:

```toml
[widgets.clock]
anchor = "top-left"
offset = [60, 50]
size = 180
weight = 200
color = "accent/80"

[widgets.date]
offset = [8, 130]
font = "Noto Serif"
```

`[widgets.labels.NAME]` adds more texts: times, or the output of a command such as the weather.

`axes` sets the other axes of a variable font, for all widgets or for one, so there is no need for a
frozen copy: `axes = { ROND = 100, wdth = 90 }`. The screen says if the font lacks an axis.

Every widget has an `enter` animation, for example a clock that flies in from the top and a date that
follows:

```toml
[widgets.clock]
enter = { effect = "slide-down", distance = 420, duration = 900, curve = "overshoot" }

[widgets.date]
enter = { effect = "fade", delay = 800 }
```

- `/etc/mlock/config.toml` is for the greeter and the lockscreen.
- `~/.config/mlock/config.toml` is for the lockscreen and overrides single keys of the other one, so
  it may contain only what you change. If it includes a theme, that replaces the theme of `/etc`. Symlinks into a dotfiles repository
  are fine; if you link single files instead of the directory, link the included ones too.

The greeter runs as another user before you log in and cannot read your home directory, so a symlink
from `/etc` does not work either. To give it your look, copy the files after changing them:

```sh
sudo install -Dm644 -t /etc/mlock ~/.config/mlock/{config,theme}.toml
sudo install -Dm644 -t /etc/mlock/themes ~/.config/mlock/themes/*.toml
```

Fonts in `~/.local/share/fonts` are missing there for the same reason; install them in
`/usr/local/share/fonts` for the greeter.

A path starting with `~/` works in your lockscreen but not in the greeter, which then shows a plain
background; put a shared wallpaper in `/etc/mlock/`.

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

## Backgrounds

Set in `[background]` of the theme; try it with `--preview`. The first of these that is set and can be loaded is
shown:

1. `image`: a PNG, JPEG or WebP. Put it where the `greeter` user can read it too, such as
   `/etc/mlock/wallpaper.png`. `blur` softens it.
2. `shader`: `aurora`, `waves`, `starfield`, or the absolute path of your own `.wgsl` file:

  ```wgsl
  fn background(position: vec2<f32>) -> vec3<f32> {
      let uv = position / u.u_resolution;
      let glow = 0.1 + 0.1 * sin(u.u_time) + 0.2 * u.u_typing_energy;
      return vec3<f32>(uv * glow, glow);
  }
  ```

  `position` is the pixel and the result an sRGB colour. Test your shaders in the preview: an
  invalid one is skipped, but one that hangs the GPU hangs the lockscreen.

3. `colors.background`: the plain colour.

If a file sets `image` or `shader`, it replaces both of the files it overrides.
If something cannot be loaded, the screen says so and shows the next one.

`dim` fades either one towards `colors.background`. After its fade-in a wallpaper is redrawn
only when the UI changes. A shader redraws every frame, and freezes after `pause_after` seconds without input or
while the monitor is off.

## Source

- `crates/core`: config, widgets, UI state machine, layout, springs, secret buffer
- `crates/render`: the wgpu (Vulkan) renderer
- `crates/auth`: `AuthBackend` with the PAM and greetd implementations
- `crates/app`: CLI, Wayland client, preview
