# Install

mlock needs a Vulkan driver and a compositor with `ext-session-lock-v1`, such as Hyprland or niri.

## With the script

```sh
curl -fsSLO https://github.com/martasskv5/mlock/releases/latest/download/install.sh
sh install.sh --preview    # only look at it, in a window
sh install.sh              # install it
```

It downloads the latest release, for x86_64 systems with glibc 2.44 or newer, such as an up-to-date Arch.
On others, clone the repository and run `./install.sh` there, which builds mlock first. That needs Rust and
the development files of PAM and libxkbcommon.

- The preview installs nothing, locks nothing and never talks to PAM or greetd. Its password is `mlock`;
  anything else shows the error state. `--preview greeter` shows the login screen.
- Installing asks for your password through `sudo`. Files in `/etc` that you changed are kept, and the
  shipped ones go next to them as `.new`.
- It does not lock the screen, and does not replace your login screen.

To update, run it again.

## By hand

In a clone of the repository:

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

## Test it without risk

`scripts/nested-test.sh lock` checks real locking and unlocking, and `scripts/nested-test.sh greeter`
a login through a mock greetd. Both run inside a nested Hyprland window (append `niri` to use an
invisible niri, which needs `weston`) that has no access to your session.

Next: [the first real lock](first-lock.md).
