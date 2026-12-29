# Making a theme

A theme is one file with the background, the colours, the animations and the widgets. This page builds
one step by step; the [reference](configuration.md) has every option.

## Start

Create `~/.config/mlock/themes/mine.toml` with only what you want to change. Everything else keeps its
default, so an empty file is a valid theme.

```toml
[background]
image = "~/Pictures/wallpaper.jpg"
blur = 20
dim = 0.4

[colors]
accent = "#fab387"
```

Then make it the theme in use and look at it:

```sh
echo 'include = ["themes/mine.toml"]' > ~/.config/mlock/theme.toml
mlock --preview
```

This needs a `~/.config/mlock/config.toml` that includes `theme.toml`, like
[the one shipped](https://github.com/martasskv5/mlock/blob/main/dist/config.toml). The preview locks nothing and its password is `mlock`. It reads
the files when it starts, so close and open it again after a change. If there is a mistake, it names
the file and the line instead of opening.

## Place the widgets

`anchor` picks a point of the screen and `offset` moves the widget from there, right and down:

```toml
[widgets.clock]
anchor = "top-left"
offset = [60, 50]
size = 180
weight = 200

[widgets.date]
offset = [6, 120]
```

The date follows the clock, because its default anchor is `"clock"`: its offset counts from the middle
of the clock, so a bigger clock needs a bigger one. The username and the message follow the input field in the same way. Give them a point of
the screen as anchor to place them on their own.

Lengths are pixels on a 1080p monitor. They grow and shrink with the height of the real one, so a theme
looks the same on a 4K monitor.

## Colour it

Give the palette names a value in `[colors]`, and use the names in the widgets. Then one line changes
the whole theme. A number after `/` is the opacity in percent:

```toml
[colors]
accent = "#cba6f7"

[widgets.clock]
color = "accent"

[widgets.date]
color = "accent/70"
```

## Choose a font

`fc-list : family` lists the installed ones. Set it for all widgets, for one, or both. If a font is
missing, the screen says so.

```toml
[widgets]
font = "Google Sans Flex"
axes = { ROND = 100 }

[widgets.clock]
font = "Proxima Soft, sans-serif"
```

Several names separated by commas mean the first one that is installed. `axes` is for
[variable fonts](configuration.md#fonts).

## Add texts

Every `[widgets.labels.NAME]` is one more text, with a name you choose. It shows the time in some
format, or what a command prints:

```toml
[widgets.labels.week]
anchor = "bottom"
offset = [0, -80]
format = "Week %V"

[widgets.labels.battery]
anchor = "bottom-right"
offset = [-40, -80]
command = ["sh", "-c", "echo $(cat /sys/class/power_supply/BAT0/capacity) %"]
interval = 60
```

## Big letters and plates

`figlet` writes a text in big letters made of small characters, and a shape goes behind it:

```toml
[widgets.clock]
anchor = "center"
offset = [0, 0]
format = "%H:%M"
figlet = "ANSI Shadow"
size = 20

[widgets.shapes.plate]
width = 700
height = 220
radius = 20
fill = "field/60"
```

`size` is that of the small characters. See the [reference](configuration.md#figlet) for where to put the
fonts.

## Show what is playing

```toml
[widgets.music]
visible = true
```

This adds a card with the cover, the title, the progress and buttons at the bottom of the lockscreen. See
its [options](configuration.md#widgetsmusic) for the place, the colours and the players.

## Animate it

Every widget has an `enter` animation. With delays, one follows the other:

```toml
[animation]
leave = 300

[widgets.clock]
enter = { effect = "slide-down", distance = 420, duration = 900, curve = "overshoot" }

[widgets.date]
enter = { effect = "fade", delay = 800 }
```

After the right password the widgets leave the way they came, all at once, within `leave` milliseconds.

## More ideas

A stacked clock, hours above minutes:

```toml
[widgets.clock]
format = "%H"
offset = [0, -240]

[widgets.labels.minutes]
anchor = "clock"
offset = [0, 130]
size = 128
weight = 600
format = "%M"
```

Nothing but the clock until you type:

```toml
[widgets.date]
visible = false

[widgets.username]
visible = false

[widgets.settings]
visible = false

[widgets.input]
hide_when_empty = true
```

A soft shadow, for a bright wallpaper:

```toml
[widgets.clock]
shadow_color = "#000000/50"
shadow_blur = 16
```

A clock of frosted glass that grows out of the top edge:

```toml
[widgets.clock]
glass = true
color = "text/60"
enter = { effect = "slide-down", distance = 400, scale = 0.1, duration = 900 }
```

A password field that is a small pill with a lock until you type:

```toml
[widgets.input]
anchor = "top"
offset = [0, 42]
idle_width = 52
```

A video, which needs `ffmpeg`:

```toml
[background]
video = "~/Videos/rain.mp4"
```

The blurred desktop instead of a wallpaper:

```toml
[background]
desktop = true
blur = 60
```

[pixie.toml](https://github.com/martasskv5/mlock/blob/main/dist/themes/pixie.toml), [glass.toml](https://github.com/martasskv5/mlock/blob/main/dist/themes/glass.toml) and
[latch.toml](https://github.com/martasskv5/mlock/blob/main/dist/themes/latch.toml) put these together.

## Share parts between themes

A theme can include other files, relative to itself, and wins over them. So several themes can use the
same palette or layout:

```toml
include = ["../palettes/mocha.toml", "../layouts/corner.toml"]

[background]
image = "~/Pictures/wallpaper.jpg"
```

## Switch by script

`theme.toml` is there to be overwritten. The next lock uses the new theme; a running one keeps its own.
This picks a random theme:

```sh
cd ~/.config/mlock || exit
theme=$(find themes -name '*.toml' | shuf -n 1)
echo "include = [\"$theme\"]" > theme.toml
```
