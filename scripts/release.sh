#!/bin/sh
# Builds the files of a GitHub release into target/dist. Publishes nothing.
set -eu
cd "$(dirname "$0")/.."
out=$PWD/target/dist
archive=mlock-x86_64-linux.tar.gz

# Panic messages contain source paths; keep the home directory out of them.
RUSTFLAGS="--remap-path-prefix=$PWD=mlock --remap-path-prefix=$HOME=home" \
    cargo build --release --locked --target-dir target/dist-build
if grep -qaF "$HOME" target/dist-build/release/mlock; then
    echo "the binary contains $HOME" >&2
    exit 1
fi

rm -rf "$out"
mkdir -p "$out/mlock"
cp target/dist-build/release/mlock install.sh LICENSE "$out/mlock"
cp -r dist "$out/mlock/dist"
tar -C "$out" --owner=0 --group=0 --numeric-owner --sort=name -czf "$out/$archive" mlock
rm -r "$out/mlock"
cp install.sh "$out"
(cd "$out" && sha256sum "$archive" >"$archive.sha256")
ls -l "$out"
