# Lock before sleep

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
