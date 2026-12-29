# mlock

A Wayland lockscreen and a `greetd` login screen in one program. Both are drawn by the same Vulkan
renderer and share one theme.

![The glass theme](images/glass.webp)

- **Themes in plain TOML.** Place, size, font, colour and animation of every widget, in a file you can
  keep in your dotfiles.
- **More than a clock.** Texts from commands, images, shapes, figlet letters, frosted glass, a music card.
- **Moving backgrounds.** Wallpapers, the blurred desktop, or shaders, including your own.
- **Nothing left running.** mlock starts to lock, and exits after unlocking.
- **Light.** The login screen is there in a fifth of a second and takes 83 MB, see
  [the comparison with SDDM](performance.md).
- **Safe by design.** It uses `ext-session-lock-v1`, so if mlock crashes the session stays locked. The
  password is checked by PAM and wiped from memory right after.

## Look at it first

The preview runs in a window, locks nothing, and its password is `mlock`:

```sh
curl -fsSLO https://github.com/martasskv5/mlock/releases/latest/download/install.sh
sh install.sh --preview
```

## Where to go

1. [Install](install.md)
2. [The first real lock](first-lock.md)
3. [Pick a theme](gallery.md) or [make one](themes.md)
4. [Replace SDDM with greetd](greeter.md)
