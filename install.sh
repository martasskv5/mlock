#!/bin/sh
# Installs mlock, or shows it in a window without installing anything.
#
#   install.sh                      install to /usr/local/bin and /etc
#   install.sh --preview [greeter]  only look at it; needs no root and leaves nothing behind
#
# In a clone of the repository it builds mlock first. Anywhere else it downloads the latest release.
# It never locks the screen, and does not touch the display manager.
set -eu

URL=https://github.com/martasskv5/mlock/releases/latest/download
ARCHIVE=mlock-x86_64-linux.tar.gz

say() { printf '%s\n' "$*"; }
fail() {
    printf 'install.sh: %s\n' "$*" >&2
    exit 1
}
usage() {
    say "Usage: install.sh                               Install mlock"
    say "       install.sh --preview [lock|greeter] ...  Only show it in a window; the password is mlock"
}

# Sets $bin and $dist, the binary and the folder with the files that go with it.
find_files() {
    here=
    # Piped into a shell, $0 is the shell and there is nothing next to it.
    case $0 in *install.sh) here=$(cd "$(dirname "$0")" && pwd) ;; esac

    if [ -n "$here" ] && [ -f "$here/crates/app/Cargo.toml" ]; then
        command -v cargo >/dev/null || fail "building needs Rust: https://rustup.rs"
        (cd "$here" && cargo build --release --locked --target-dir target)
        bin=$here/target/release/mlock
        dist=$here/dist
    elif [ -n "$here" ] && [ -x "$here/mlock" ] && [ -d "$here/dist" ]; then
        bin=$here/mlock
        dist=$here/dist
    else
        [ "$(uname -sm)" = "Linux x86_64" ] ||
            fail "there is a release for x86_64 Linux only; clone the repository and run install.sh there"
        tmp=$(mktemp -d)
        trap 'rm -rf "$tmp"' EXIT
        trap 'exit 1' HUP INT TERM
        say "Downloading $URL/$ARCHIVE"
        for file in "$ARCHIVE" "$ARCHIVE.sha256"; do
            curl -fsSL --proto '=https' -o "$tmp/$file" "$URL/$file" || fail "could not download $file"
        done
        (cd "$tmp" && sha256sum --quiet -c "$ARCHIVE.sha256") || fail "the download is damaged"
        tar -xzf "$tmp/$ARCHIVE" -C "$tmp"
        bin=$tmp/mlock/mlock
        dist=$tmp/mlock/dist
    fi

    # The error of the loader names the library or the glibc version that is missing.
    "$bin" --version >/dev/null ||
        fail "mlock does not run here; clone the repository and run install.sh there to build it for this system"
}

# Installs a configuration file, but never over one that was changed.
config() {
    target=$DESTDIR$2
    if [ -e "$target" ] && ! cmp -s "$1" "$target"; then
        $sudo install -Dm644 "$1" "$target.new"
        say "Kept your $2; the shipped one is $2.new"
    else
        $sudo install -Dm644 "$1" "$target"
    fi
}

main() {
    case ${1-} in
    "") ;;
    --preview)
        [ -n "${WAYLAND_DISPLAY-}" ] || fail "the preview needs a running Wayland session"
        find_files
        say "The password of the preview is: mlock"
        "$bin" "$@"
        return
        ;;
    -h | --help)
        usage
        return
        ;;
    *)
        usage >&2
        exit 2
        ;;
    esac

    # For packaging and tests: install below another directory, as the current user.
    DESTDIR=${DESTDIR-}
    sudo=
    if [ -z "$DESTDIR" ] && [ "$(id -u)" != 0 ]; then
        command -v sudo >/dev/null || fail "run this as root"
        sudo=sudo
    fi

    find_files
    say "Installing to $DESTDIR/usr/local/bin, $DESTDIR/etc/mlock and $DESTDIR/etc/pam.d"
    $sudo install -Dm755 "$bin" "$DESTDIR/usr/local/bin/mlock"
    config "$dist/pam.d/mlock" /etc/pam.d/mlock
    config "$dist/tmpfiles.d/mlock.conf" /etc/tmpfiles.d/mlock.conf
    config "$dist/config.toml" /etc/mlock/config.toml
    config "$dist/theme.toml" /etc/mlock/theme.toml
    for theme in "$dist"/themes/*.toml; do
        config "$theme" "/etc/mlock/themes/${theme##*/}"
    done
    # The folder belongs to the user of greetd, who may not exist yet.
    if [ -z "$DESTDIR" ] && id greeter >/dev/null 2>&1; then
        $sudo systemd-tmpfiles --create /etc/tmpfiles.d/mlock.conf
    fi

    say ""
    say "Installed $("$bin" --version). Look at it with: mlock --preview"
    say "Read about the first real lock before you try it: https://github.com/martasskv5/mlock"
}

# On the last line, so that a download cut short runs nothing.
main "$@"
