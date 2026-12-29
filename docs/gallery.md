# Themes

These come with mlock. Pick one by naming it in `~/.config/mlock/theme.toml`:

```sh
echo 'include = ["themes/pixie.toml"]' > ~/.config/mlock/theme.toml
mlock --preview
```

This needs a `~/.config/mlock/config.toml` that includes `theme.toml`, and the theme in
`~/.config/mlock/themes`. Copy both from
[`dist`](https://github.com/martasskv5/mlock/tree/main/dist).

The wallpapers in the pictures do not come with mlock and belong to their authors. Set your own as `image`
in [`[background]`](configuration.md#background). The one behind the default theme is a still of the `waves`
shader.

## Default

![Default theme](images/default.webp)

[default.toml](https://github.com/martasskv5/mlock/blob/main/dist/themes/default.toml) lists every option
with its default.

## Pixie

![Pixie theme while typing](images/pixie-typing.webp)

A stacked clock that drops in from the top. The password field appears once you type. The weather comes
from wttr.in, which sees your IP address; remove the label if you do not want that. Needs the font Google
Sans Flex. [pixie.toml](https://github.com/martasskv5/mlock/blob/main/dist/themes/pixie.toml)

## Glass

![Glass theme while typing](images/glass-typing.webp)

A clock of frosted glass that grows out of a small password field and shrinks back into it. Needs the font
Google Sans Flex. [glass.toml](https://github.com/martasskv5/mlock/blob/main/dist/themes/glass.toml)

## Latch

![Latch theme while typing](images/latch-typing.webp)

Big block letters on a light plate. Needs a [figlet font](configuration.md#figlet).
[latch.toml](https://github.com/martasskv5/mlock/blob/main/dist/themes/latch.toml)
