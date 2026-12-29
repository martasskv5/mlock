# Install

mlock needs a Vulkan driver and a compositor with `ext-session-lock-v1`, such as Hyprland or niri.
Building it needs Rust and the headers of PAM and libxkbcommon.

```sh
git clone https://github.com/martasskv5/mlock.git
cd mlock
```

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

## Install the files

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

Next: [the first real lock](first-lock.md).
