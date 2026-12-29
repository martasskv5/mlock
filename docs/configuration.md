# Configuration reference

For a walk through the most useful options, see [Making a theme](themes.md).

- [Files](#files)
- [`[lock]`](#lock) and [`[greeter]`](#greeter)
- [`[background]`](#background)
- [`[colors]`](#colors)
- [`[animation]`](#animation)
- [`[widgets]`](#widgets): [common options](#common-options), [clock](#widgetsclock-and-widgetsdate),
  [date](#widgetsclock-and-widgetsdate), [username](#widgetsusername), [message](#widgetsmessage),
  [input](#widgetsinput), [settings](#widgetssettings), [labels](#widgetslabelsname),
  [images](#widgetsimagesname), [shapes](#widgetsshapesname), [music](#widgetsmusic)
- [Fonts](#fonts)
- [When something is wrong](#when-something-is-wrong)

## Files

| File | Contents |
| --- | --- |
| [config.toml](https://github.com/martasskv5/mlock/blob/main/dist/config.toml) | The lockscreen and the greeter |
| [theme.toml](https://github.com/martasskv5/mlock/blob/main/dist/theme.toml) | One line that names the theme in use |
| [themes/default.toml](https://github.com/martasskv5/mlock/blob/main/dist/themes/default.toml) | The default theme, with every option |
| [themes/pixie.toml](https://github.com/martasskv5/mlock/blob/main/dist/themes/pixie.toml) | A stacked clock, after a hyprlock theme |
| [themes/glass.toml](https://github.com/martasskv5/mlock/blob/main/dist/themes/glass.toml) | A clock of frosted glass that grows out of the password field |
| [themes/latch.toml](https://github.com/martasskv5/mlock/blob/main/dist/themes/latch.toml) | Big block letters on a light plate, after a hyprlock theme |

They are in `/etc/mlock` for the greeter and the lockscreen, and in `~/.config/mlock` (or
`$XDG_CONFIG_HOME/mlock`) for the lockscreen alone. Every file and every option may be missing. With
`--config PATH` only that file counts, with what it includes.

### `include`

mlock itself only opens `config.toml`. All others are found through `include`, a list of paths relative
to the file it is in, or starting with `~/`:

```toml
include = ["theme.toml"]
```

- The including file wins over the included ones, and a later one in the list over an earlier one.
- Included files can include others, up to five levels deep.
- Any section can be in any file. The split into the files above is only a habit.

### System and user files

`~/.config/mlock/config.toml` wins over `/etc/mlock/config.toml` option by option, with one exception: if
it includes a theme, `[background]`, `[colors]`, `[animation]` and `[widgets]` of `/etc` are ignored, so
that two themes never mix.

The greeter runs before you log in, as another user who cannot read your home directory. Links from
`/etc` into it do not work either, so copy the files to give the greeter your look:

```sh
sudo install -Dm644 -t /etc/mlock ~/.config/mlock/{config,theme}.toml
sudo install -Dm644 -t /etc/mlock/themes ~/.config/mlock/themes/*.toml
```

The wallpaper and the fonts have to be readable too: put them in `/etc/mlock` and
`/usr/local/share/fonts`.

In your own directory links are fine, for example into a dotfiles repository. Paths in `include` start
from where the link is, not from its target.

## `[lock]`

| Option | Default | |
| --- | --- | --- |
| `pam_service` | `"mlock"` | Name of the file in `/etc/pam.d` that checks the password |
| `power_actions` | `["suspend"]` | Offered in the settings popover: `"suspend"`, `"reboot"`, `"poweroff"`. They need no password |

## `[greeter]`

| Option | Default | |
| --- | --- | --- |
| `default_user` | not set | Preselected until somebody has logged in; after that the last user is |
| `command` | `["start-hyprland"]` | The session to start, unless another one is picked in the popover |
| `x11_wrapper` | `["startx", "/usr/bin/env"]` | Put in front of the command of X11 sessions |
| `env` | `[]` | More variables for the session, like `["KEY=value"]` |

## `[background]`

| Option | Default | |
| --- | --- | --- |
| `desktop` | `false` | `true` shows what was on the screen before locking |
| `video` | `""` | A video or GIF; an absolute path, or one starting with `~/`. See [below](#video) |
| `gpu_video` | `true` | Decodes the video on the GPU if it can. See [below](#video) |
| `image` | `""` | PNG, JPEG or WebP; an absolute path, or one starting with `~/` |
| `shader` | `""` | `"aurora"`, `"waves"`, `"starfield"`, or the path of a `.wgsl` file |
| `blur` | `0.0` | Blur of the desktop, video or image in pixels, 0 to 200 |
| `dim` | `0.3` | Fades the desktop, video, image or shader towards `colors.background`, 0 to 1 |
| `pause_after` | `60` | Seconds without input after which a shader or video freezes; 0 for never |

The first of these that is set and can be loaded is shown: the desktop, the video, the image, the shader,
the plain `colors.background`. A file that sets one of `desktop`, `video`, `image` and `shader` replaces all
four of the files it wins over.

With `desktop`, everyone in front of the locked screen sees your windows. A `blur` of 40 or more makes
text unreadable:

```toml
[background]
desktop = true
blur = 60
```

It works on compositors with `wlr-screencopy`, such as Hyprland and niri, but not in the greeter. The
pictures stay in memory and are never saved.

A background picked in the settings popover is remembered until you pick another one or change the
configured one.

### Video

```toml
[background]
video = "~/Videos/rain.mp4"
image = "~/Pictures/rain.jpg"
```

The video repeats without sound, on all monitors at once. The image is only for the case that the video
cannot be shown.

It needs `ffmpeg`, which runs next to mlock for as long as the screen is locked. The video stops after
`pause_after` seconds without input and while the monitors are off, and then takes no more power. Until
then it costs more than an image or a built-in shader. Pictures are scaled down to 1920x1080 and 60 per
second at most, so a larger video looks no better and only takes more work.

The GPU decodes the video if it can: with CUDA on NVIDIA, with VA-API on AMD and Intel. Otherwise, or if
that stops working, the CPU does. The GPU way takes 100 to 200 MB more memory, and the video appears a
fraction of a second later. For a small video, `gpu_video = false` may be the better choice.

For the greeter, the file has to be readable by everyone, for example in `/etc/mlock`.

### Your own shader

```wgsl
fn background(position: vec2<f32>) -> vec3<f32> {
    let uv = position / u.u_resolution;
    let glow = 0.1 + 0.1 * sin(u.u_time) + 0.2 * u.u_typing_energy;
    return vec3<f32>(uv * glow, glow);
}
```

`position` is the pixel, and the result an sRGB colour.

| Input | |
| --- | --- |
| `u.u_resolution` | Size of the monitor in pixels |
| `u.u_time` | Seconds of animation so far |
| `u.u_typing_energy` | 1 right after a key press, then falling to 0 |

Try it in the preview first. An invalid shader is skipped, but one that hangs the GPU hangs the
lockscreen. A shader is drawn anew for every frame, so it needs more power than an image.

## `[colors]`

| Option | Default | Used for |
| --- | --- | --- |
| `background` | `"#11111b"` | Behind everything, and what `dim` fades to |
| `text` | `"#cdd6f4"` | Clock, username, messages, dots |
| `muted` | `"#9399b2"` | Date, placeholder, gear, border of the input field |
| `field` | `"#1e1e2e"` | Input field |
| `accent` | `"#89b4fa"` | Border of the input field while typing, and the choices in the popover |
| `error` | `"#f38ba8"` | Errors |
| `panel` | `"#1e1e2e99"` | Tint of the settings popover; its opacity is the strength of the tint |

Colours here are `"#rrggbb"`, or `"#rrggbbaa"` with an opacity.

Every colour option of a widget takes such a value or one of the names above. Both can be followed by an
opacity in percent: `"accent/50"`, `"#000000/50"`.

## `[animation]`

| Option | Default | |
| --- | --- | --- |
| `speed` | `1.0` | Of all of these and every `enter`; 2 is twice as fast, up to 100. 0 turns them off |
| `background` | `900` | Milliseconds that the image or shader takes to appear, up to 10000 |
| `leave` | `0` | Milliseconds that the widgets take to leave after the right password, up to 2000. The unlock waits for it |

## `[widgets]`

These apply to all widgets, on top of their own:

| Option | Default | |
| --- | --- | --- |
| `font` | `"sans-serif"` | For every widget without its own, see [Fonts](#fonts) |
| `axes` | `{}` | Settings of a variable font, see [Fonts](#fonts) |
| `monitors` | `[]` | The monitors that show the widgets, see [below](#monitors); empty for all |
| `scale` | `1.0` | Size of everything, and of the offsets; 0.1 to 10 |
| `opacity` | `1.0` | 0 to 1 |

### Common options

The clock, the date, the username, the message and the labels all have these:

| Option | |
| --- | --- |
| `visible` | `false` hides it |
| `monitors` | The monitors that show it, see [below](#monitors); empty for those of `[widgets]` |
| `anchor` | Where it goes, see [below](#anchor-and-offset) |
| `offset` | `[right, down]` from the anchor; negative numbers go left and up |
| `scale` | Size of the whole widget, 0.1 to 10 |
| `opacity` | 0 to 1 |
| `font` | Empty for the one of `[widgets]` |
| `axes` | Added to those of `[widgets]` |
| `size` | Font size, 1 to 600 |
| `weight` | 100 (thin) to 900 (black); 400 is regular and 700 bold |
| `line_height` | `1.2`; the distance between two lines as a multiple of `size`, 0.1 to 10 |
| `letter_spacing` | `0`; added between two characters as a multiple of `size`, -0.5 to 5 |
| `text_align` | `"auto"`; the side that several lines share: `"left"`, `"center"` or `"right"`. `"auto"` takes that of the anchor |
| `figlet` | A figlet font for big letters made of small characters, see [below](#figlet) |
| `color` | A [colour](#colors) |
| `shadow_color` | A colour; the default is transparent, for no shadow |
| `shadow_offset` | `[right, down]` from the text |
| `shadow_blur` | How far the shadow spreads, 0 to 200 |
| `glass` | `true` fills the text with the blurred background. It shines through brighter and more colourful than it is. The opacity of `color` is how much of it covers the glass, as in `"text/50"`. Glass has no shadow |
| `enter` | How it appears, see [below](#enter) |

All lengths are pixels on a 1080p monitor and scale with the height of the real one. On narrow, upright
monitors they shrink to fit the width.

In a `format`, `\n` starts a new line: `format = "%H\n%M"` is a stacked clock.

#### `figlet`

```toml
[widgets.clock]
figlet = "ANSI Shadow"
size = 20
```

This writes the text in big letters, like the program `figlet`, which need not be installed. It takes the
name of a font in `~/.local/share/figlet`, `/usr/share/figlet` or `/usr/share/figlet/fonts`, or the path
of an `.flf` file. There are many at [figlet.org](http://www.figlet.org/fontdb.cgi) and in the
[collection of xero](https://github.com/xero/figlet-fonts).

- `size`, `weight` and `font` are those of the small characters. Without a `font` of its own the widget
  uses `"monospace"`, because the characters have to be equally wide.
- Block characters like `█` and `▀` join without gaps, whatever the `line_height`. That and
  `letter_spacing` change the proportions.
- Letters stand side by side in their full width, as with `figlet -W`. Characters that the font lacks are
  left out.
- If the font is missing, the screen says so and the text keeps its normal look.
- The greeter cannot read fonts in your home directory.

#### `monitors`

By default every monitor shows everything. This puts the widgets on one and leaves the others with only
the background, except for a clock on the second:

```toml
[widgets]
monitors = ["DP-1"]

[widgets.clock]
monitors = ["DP-1", "HDMI-A-1"]
```

`niri msg outputs` and `hyprctl monitors` list the names. A widget whose monitors are all disconnected
shows on every other one, so the password field cannot get lost. Typing works wherever you look. The
preview and the greeter have only one window and show everything.

#### `anchor` and `offset`

| | | |
| --- | --- | --- |
| `"top-left"` | `"top"` | `"top-right"` |
| `"left"` | `"center"` | `"right"` |
| `"bottom-left"` | `"bottom"` | `"bottom-right"` |

The matching point of the widget is put on that point of the screen: with `"top-right"` the text ends at
the right edge, and grows to the left.

The date, the username, the message, the labels, the images and the shapes can also have the anchor `"clock"` or `"input"`. Then
the offset counts from the middle of that widget. They follow when it is moved, their distance follows
its `scale`, and next to a left or right aligned clock they align like it.

#### `enter`

```toml
[widgets.clock]
enter = { effect = "slide-down", distance = 420, duration = 900, delay = 120, curve = "overshoot" }
```

| Option | Default | |
| --- | --- | --- |
| `effect` | `"fade"` | `"none"`, `"fade"`, `"slide-down"` (from above), `"slide-up"` (from below), `"slide-left"` (from the right), `"slide-right"` (from the left), `"zoom"`. All but `"none"` also fade |
| `delay` | `0` | Milliseconds before it starts |
| `duration` | `500` | Milliseconds |
| `distance` | `60` | How far it slides |
| `scale` | not set | Size at the start, as a part of the full one, 0 to 10. Without it only `"zoom"` changes the size, from 0.6 |
| `curve` | `"smooth"` | `"linear"`, `"smooth"` (slows down), `"overshoot"` (goes a little too far and returns), `"bounce"` |

With `animation.leave`, widgets leave in the opposite direction. Widgets do not carry each other along
while they enter: a date anchored to the clock needs an `enter` of its own. The input field appears at
once if you start typing early.

### `[widgets.clock]` and `[widgets.date]`

The [common options](#common-options), and:

| Option | Clock | Date |
| --- | --- | --- |
| `format` | `"%H:%M"` | `"%A, %-d %B"` |

The clock can only be anchored to the screen. Defaults of the others:

| Option | Clock | Date |
| --- | --- | --- |
| `anchor` | `"center"` | `"clock"` |
| `offset` | `[0, -173]` | `[0, 96]` |
| `size` | `128` | `26` |
| `weight` | `600` | `400` |
| `color` | `"text"` | `"muted"` |

Useful parts of a format:

| | | | |
| --- | --- | --- | --- |
| `%H` | Hour, 00 to 23 | `%A` | Name of the weekday |
| `%I` | Hour, 01 to 12 | `%a` | The same, short |
| `%p` | AM or PM | `%B` | Name of the month |
| `%M` | Minute | `%b` | The same, short |
| `%S` | Second | `%m` | Month, 01 to 12 |
| `%d` | Day, 01 to 31 | `%Y` | Year |
| `%-d` | Day without the zero | `%V` | Week of the year |

[All of them](https://docs.rs/chrono/latest/chrono/format/strftime/index.html). `%%` is a percent sign,
and other text stays as it is.

### `[widgets.username]`

The [common options](#common-options). Defaults: `anchor = "input"`, `offset = [0, -58]`, `size = 22`,
`weight = 500`, `color = "text"`.

### `[widgets.message]`

Errors, notices and the Caps Lock warning. The [common options](#common-options), and:

| Option | Default | |
| --- | --- | --- |
| `error_color` | `"error"` | For errors, instead of `color` |
| `caps_lock_color` | `"muted"` | For the Caps Lock warning |

Defaults of the others: `anchor = "input"`, `offset = [0, 60]`, `size = 18`, `weight = 400`,
`color = "text"`. If you hide it, you will not see why a login was refused.

If the system counts wrong passwords with `pam_faillock`, the lockscreen shows how many are left, and
counts down while none is accepted. The limits are in `/etc/security/faillock.conf`.

### `[widgets.input]`

| Option | Default | |
| --- | --- | --- |
| `hide_when_empty` | `false` | Hides the password field until you type. It stays for other questions, such as the username |
| `monitors` | `[]` | See [`monitors`](#monitors) |
| `anchor` | `"center"` | A point of the [screen](#anchor-and-offset) |
| `offset` | `[0, 130]` | |
| `scale` | `1.0` | 0.1 to 10 |
| `opacity` | `1.0` | 0 to 1 |
| `width` | `340` | 100 to 2000 |
| `idle_width` | `0` | If set, the field is this narrow and shows a lock while it waits for a password. It then grows with what you type, up to `width`; up to 2000 |
| `height` | `56` | 24 to 400 |
| `radius` | `28` | Of the corners, 0 to 200; half the height makes a pill |
| `fill` | `"field"` | |
| `border_width` | `2` | 0 to 50 |
| `border_color` | `"muted/35"` | |
| `active_color` | `"accent"` | The border while typing |
| `error_color` | `"error"` | The border after a wrong password |
| `error_fill` | `"#00000000"` | Covers `fill` after a wrong password; the default is transparent, for no change |
| `font` | `""` | Empty for the one of `[widgets]` |
| `axes` | `{}` | Added to those of `[widgets]` |
| `size` | `20` | Font size, 1 to 200 |
| `weight` | `400` | 100 to 900 |
| `text_color` | `"text"` | Visible answers, such as the username |
| `placeholder_color` | `"muted"` | |
| `dot_color` | `"text"` | |
| `dot_size` | `10` | 1 to 100 |
| `dot_spacing` | `20` | Between the middles of two dots, 1 to 200 |
| `typing_indicator` | `"pop"` | What the dots do on a key press: `"pop"`, `"drop"`, `"pulse"` or `"none"` |
| `enter` | fade | See [`enter`](#enter) |

### `[widgets.settings]`

The gear, and the popover it opens.

| Option | Default | |
| --- | --- | --- |
| `visible` | `true` | `false` hides the gear; `Ctrl+,` still opens the popover |
| `monitors` | `[]` | Of the gear, see [`monitors`](#monitors) |
| `anchor` | `"bottom-right"` | A corner: `"top-left"`, `"top-right"`, `"bottom-left"` or `"bottom-right"` |
| `margin` | `32` | Distance from both edges, 0 to 400 |
| `scale` | `1.0` | Of the gear and the popover, 0.1 to 10 |
| `opacity` | `1.0` | Of the gear |
| `size` | `26` | Of the gear, 12 to 100 |
| `color` | `"muted"` | |
| `active_color` | `"text"` | While the popover is open or the pointer is on the gear |
| `font` | `""` | Of the popover |
| `axes` | `{}` | Of the popover |
| `radius` | `18` | Corners of the popover, 0 to 100 |
| `enter` | fade | Of the gear, see [`enter`](#enter) |

The colours of the popover come from `[colors]`.

### `[widgets.labels.NAME]`

As many additional texts as you like, each under its own name. The [common options](#common-options), and
either a `format` or a `command`:

| Option | Default | |
| --- | --- | --- |
| `format` | `""` | A time, like for the [clock](#widgetsclock-and-widgetsdate); plain text works too |
| `command` | `[]` | A program and its arguments; its output is shown on one line |
| `multiline` | `false` | `true` keeps the lines and spaces of the output |
| `interval` | `0` | Seconds between two runs of the command; 0 runs it once |

Defaults of the others: `anchor = "center"`, `offset = [0, 0]`, `size = 20`, `weight = 400`,
`color = "text"`.

```toml
[widgets.labels.weather]
anchor = "top-right"
offset = [-40, 40]
command = ["sh", "-c", "curl -sf --max-time 10 'https://wttr.in/Oslo?format=%c+%t'"]
interval = 1800
```

- There is no shell unless you name one, as here. Without it, `~`, `$HOME` and `|` have no meaning.
- Commands run on every lock and in the preview, as your user; those in `/etc/mlock` also as the
  greeter's.
- Everyone in front of the locked screen can read the output.
- A command that fails or takes more than 15 seconds leaves the last text, and runs again after a minute
  at most. At most 200 characters are shown, or 60 lines of that length with `multiline`.

### `[widgets.images.NAME]`

As many pictures as you like, each under its own name: PNG, JPEG or WebP.

```toml
[widgets.images.avatar]
anchor = "input"
offset = [0, -170]
path = "~/.face"
width = 120
height = 120
radius = 60
```

| Option | Default | |
| --- | --- | --- |
| `path` | | An absolute path, or one starting with `~/` |
| `command` | `[]` | Instead of `path`: a program and its arguments that print a path, or nothing for no picture |
| `interval` | `0` | Seconds between two runs of the command; 0 runs it once |
| `width`, `height` | `100` | The picture is cropped to this shape; 1 to 2000 |
| `radius` | `0` | Of the corners; half the size makes a circle |
| `border_width` | `0` | 0 to 50 |
| `border_color` | `"muted/35"` | |

`visible`, `monitors`, `anchor`, `offset`, `scale`, `opacity` and `enter` work like those of the
[texts](#common-options). For commands the same rules apply as for [labels](#widgetslabelsname).

### `[widgets.shapes.NAME]`

Rectangles, as many as you like, each under its own name. They lie behind all other widgets.

```toml
[widgets.shapes.plate]
width = 700
height = 220
radius = 20
fill = "field/60"
border_width = 2
```

| Option | Default | |
| --- | --- | --- |
| `width`, `height` | `400`, `200` | 1 to 10000 |
| `radius` | `0` | Of the corners; half the size makes a circle |
| `fill` | `"field"` | |
| `border_width` | `0` | 0 to 50 |
| `border_color` | `"muted/35"` | |

`visible`, `monitors`, `anchor`, `offset`, `scale`, `opacity` and `enter` work like those of the
[texts](#common-options). To move a shape along with the clock, anchor it to `"clock"`. A text of `glass`
shows the background behind it, not the shape.

### `[widgets.music]`

A card with the song that is playing, its cover, the progress and buttons for the player. It shows while a
player has something to play, and fades away after that.

```toml
[widgets.music]
visible = true
players = ["spotify", "mpv", "firefox"]
```

| Option | Default | |
| --- | --- | --- |
| `visible` | `false` | `true` shows it |
| `monitors` | `[]` | See [`monitors`](#monitors) |
| `anchor` | `"bottom"` | A point of the [screen](#anchor-and-offset) |
| `offset` | `[0, -40]` | |
| `scale` | `1.0` | 0.1 to 10 |
| `opacity` | `1.0` | 0 to 1 |
| `width` | `500` | 360 to 2000; the height is always 140, times `scale` |
| `radius` | `10` | Of the corners, 0 to 200 |
| `fill` | `"field/60"` | |
| `border_width` | `0` | 0 to 50 |
| `border_color` | `"muted/35"` | |
| `cover` | `true` | `false` leaves out the cover |
| `progress` | `true` | `false` leaves out the times and the bar |
| `controls` | `true` | `false` leaves out the buttons |
| `cover_radius` | `5` | Corners of the cover, 0 to 200 |
| `font` | `""` | Empty for the one of `[widgets]` |
| `axes` | `{}` | Added to those of `[widgets]` |
| `color` | `"text"` | The title and the buttons |
| `muted_color` | `"muted"` | The other texts |
| `progress_color` | `"text"` | |
| `players` | `[]` | Names as listed by `playerctl -l`, the preferred first; empty for any |
| `enter` | fade | See [`enter`](#enter) |

- It needs `playerctl`, and `curl` for covers from the internet, like those of Spotify.
- Everyone in front of the locked screen can read the title and use the buttons.
- The greeter does not have it. The preview does, and its buttons control the real player.

## Fonts

Use a family name as listed by `fc-list : family`, or `"sans-serif"`, `"serif"` or `"monospace"`. Case,
spaces and hyphens do not matter. Several names separated by commas mean the first one that is
installed. If the font does not have the `weight`, the nearest one is used.

A variable font has more to set than its weight. `axes` does that, by the four-letter names of its axes:

```toml
[widgets]
font = "Google Sans Flex"
axes = { ROND = 100 }

[widgets.clock]
axes = { wdth = 80, opsz = 144 }
```

Common ones are `wdth` (width), `opsz` (the text size it is drawn for), `slnt` (slant), `GRAD` (thickness
without changing the width) and `ROND` (roundness). Which ones a font has, and their ranges, is on its
page at Google Fonts or in its documentation. Values beyond the range are moved to its end. For `wght`
use `weight`.

## When something is wrong

A misspelled option or a value out of range is an error of the whole file:

- The preview does not open and names the file, and the line if it can.
- The lockscreen and the greeter leave that file out and use the rest, so that a typo never keeps you
  from locking or logging in. If your theme suddenly looks like the default, start the preview.

Missing fonts and axes, and backgrounds that cannot be loaded, are reported on the screen.
