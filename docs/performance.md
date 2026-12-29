# Performance

The login screen of mlock next to that of SDDM.

![Graph of the first frame, memory, video memory and CPU use of both login screens; mlock is lowest in the first two](images/performance.svg)

<details>
<summary>The numbers as a table</summary>

| | First frame | Memory | Video memory | CPU while waiting |
| --- | --- | --- | --- | --- |
| **mlock**, wallpaper | 211 ms | 83 MB | 71 MB | 0 % |
| **mlock**, `aurora` shader | 211 ms | 84 MB | 51 MB | 3 % |
| SDDM, [Silent](https://github.com/uiriansan/SilentSDDM) with a video | 1483 ms | 356 MB | 365 MB | 8 % |
| SDDM, Silent with a picture | 1267 ms | 207 MB | 93 MB | 0 % |
| SDDM, maldives | 265 ms | 128 MB | 65 MB | 0.2 % |

</details>

Much depends on the theme of SDDM: with a simple one like maldives, which comes with it, the difference is
small. Silent is closer to what mlock shows.

With a wallpaper, mlock draws nothing while nothing changes. A moving shader also keeps the graphics card
busy, until it [freezes](configuration.md#background) after a minute without input.

## How it was measured

- mlock 0.1.1 and SDDM 0.21.0 with Qt 6.12.1, on a Ryzen 5 5600X and a GeForce RTX 3070, in December 2026.
- Both ran as a preview, fullscreen in the same invisible Weston at 1920x1080 and 144 Hz, one at a time.
- **First frame**: from starting the program to the first picture it hands to the compositor, median of 6
  runs. The files were already in memory, so the first start after a boot takes longer. Widgets that fly or
  fade in are complete later.
- **Memory**: the proportional set size (PSS), in which shared libraries count in part, median of 3 runs.
- **CPU**: share of one core over 4 seconds, from 3 seconds after the start, median of 3 runs.

This compares the login screens alone. What runs behind them is not included: an X server and the SDDM
daemon there, greetd and cage here. The time of a whole boot was not compared either.
