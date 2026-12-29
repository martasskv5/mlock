# mlock

A Wayland lockscreen (`ext-session-lock-v1`) and `greetd` greeter in one binary, drawn by one Vulkan
renderer and styled by the same files in `/etc/mlock`.

![The glass theme](docs/images/glass.webp)

**[Documentation](https://martasskv5.github.io/mlock/)** (also in [docs](docs/README.md))

## Try it safely

```sh
curl -fsSLO https://github.com/martasskv5/mlock/releases/latest/download/install.sh
sh install.sh --preview                    # look at it in a window
sh install.sh                              # install it
```

Or from a clone of this repository, where `./install.sh` builds it:

```sh
cargo run --release -- --preview           # the lockscreen in a window
cargo run --release -- --preview greeter   # the greeter in a window
```

The preview locks nothing and never talks to PAM or greetd. Its password is `mlock`; anything else
shows the error state. Style it with `--config PATH`.

`scripts/nested-test.sh lock` checks real locking and unlocking, and `scripts/nested-test.sh greeter`
a login through a mock greetd. Both run inside a nested Hyprland window (append `niri` to use an
invisible niri, which needs `weston`) that has no access to your session.

## Use it

1. [Install](docs/install.md)
2. [The first real lock](docs/first-lock.md): start on a spare TTY, with a way out prepared
3. [Replace SDDM with greetd](docs/greeter.md), only after the lock works for you
4. [Lock before sleep](docs/sleep.md)

## Configure it

- [Themes](docs/gallery.md): the ones shipped, and how to switch
- [Making a theme](docs/themes.md): a guide, with examples
- [Configuration reference](docs/configuration.md): every file and option
- [Settings popover](docs/settings.md): what can be changed on the screen itself

## Performance

| Login screen | First frame | Memory | CPU while waiting |
| --- | --- | --- | --- |
| **mlock**, wallpaper | 211 ms | 83 MB | 0 % |
| **mlock**, `aurora` shader | 211 ms | 84 MB | 3 % |
| SDDM, Silent theme with a video | 1483 ms | 356 MB | 8 % |
| SDDM, Silent theme with a picture | 1267 ms | 207 MB | 0 % |
| SDDM, maldives theme | 265 ms | 128 MB | 0.2 % |

Without the X server or cage behind them. [How it was measured](docs/performance.md)

## Source

- `crates/core`: config, widgets, UI state machine, layout, springs, secret buffer
- `crates/render`: the wgpu (Vulkan) renderer
- `crates/auth`: `AuthBackend` with the PAM and greetd implementations
- `crates/app`: CLI, Wayland client, preview

The website is built from `docs` with [mdBook](https://rust-lang.github.io/mdBook/): `mdbook serve`.

## License

Copyright (C) 2026 martasskv5. [GPL-3.0-or-later](LICENSE). The wallpapers in the pictures of the documentation belong to their authors.
