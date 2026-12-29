# Replace SDDM with greetd

![The greeter with its settings popover](images/greeter.webp)

Do this only after the preview and [`mlock --lock`](first-lock.md) work for you.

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

## Test it while SDDM stays the default

1. Log in on TTY 3 (`Ctrl+Alt+F3`) and stay logged in.
2. From there: `sudo systemctl stop sddm && sudo systemctl start greetd`. This ends the desktop
   session.
3. Log in through mlock. If anything fails, return to TTY 3 and run
   `sudo systemctl stop greetd && sudo systemctl start sddm`. A reboot also brings SDDM back.

## Make it permanent

```sh
sudo systemctl disable sddm.service && sudo systemctl enable greetd.service
```

## Go back

From any TTY or SSH:

```sh
sudo systemctl disable greetd.service && sudo systemctl enable sddm.service && sudo reboot
```
