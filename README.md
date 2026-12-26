# acidrain

A live Windows 11 desktop that sits between your wallpaper and your icons. It shows readings you can act on, inside a scene that moves with your machine.

![Monitor 2: limits, actions, GitHub and machine readings beside a fractured monolith](docs/monitor-1.png)

*Every number in these pictures is invented.*

It is one small Rust program. It creates no GPU context, uses no plugins, and measured about 0.5% of a Ryzen 7900X with two 1440p monitors drawing and about 45 MB of memory. A monitor covered by a window is not drawn.

## Install

Download the zip from [Releases](https://github.com/pH34r-pH/acidrain/releases), unpack it, and run:

```powershell
powershell -ExecutionPolicy Bypass -File install.ps1 -Autostart
```

Add `-Style` to theme Windows too. To build from source, clone the repo and run the same command; you need [Rust](https://rustup.rs) and the Visual Studio C++ build tools. `install.ps1 -Uninstall` removes it.

## The scene is the readout

![The wall in motion](docs/motion.gif)

Nothing is drawn over the art. Readings move the light that is already in it, scaled against your own last 24 hours: still at the minimum, moderate at the median, full at the maximum.

| Light | Reading |
|---|---|
| Pulses along the blue beam | Network. Left to right is mostly download |
| Packets in the vertical filaments, and embers | Disk. Rising is reads, falling is writes |
| Ripples in the floor | Memory paging |
| Brightness and breathing | Temperature: CPU on monitor 1, first and second GPU across monitor 2 |
| Slide to the warning color | That chip is above 80 °C |
| Bars at the bottom | Sound, with bass meeting at the gap between monitors |

## The panels

- **Codex and Claude limits.** The planner has two goals. Normally it warns when your pace will not last until the reset. When you list an extra reset, it aims to leave nothing unused, and tells you how much would be lost.
- **Burn per day** over 3, 7, 14 and 28 days, at API prices. That is a value, not a bill.
- **GitHub** contributions, private ones included, and issues opened against closed.
- **Machine.** Each strip is today's range, with ghosts of the mean, median and mode, and a block for now.
- **Act on.** Only things that need you.
- **Stream.** Start and stop OBS (two clicks, so you cannot go live by accident) and Twitch chat while you are live.

![Monitor 1 while streaming](docs/monitor-0-live.png)

Panels fill in from what you have. Nothing here needs an API key.

| Panel | Needs |
|---|---|
| Codex limit | Codex CLI or app, which logs limits locally |
| Claude limit | [`extras/claude-statusline.py`](extras/claude-statusline.py) as your status line |
| Burn per day | [T3 Code](https://t3.codes), whose local usage cache it reads |
| GitHub | [`gh`](https://cli.github.com), signed in |
| GPU | An NVIDIA card |
| CPU temperature | An AMD CPU with Radeon graphics, whose sensor sits in the same package |
| Stream | OBS with its WebSocket server on, and `twitch` set |

## Controls

| | |
|---|---|
| Click a swatch, or Ctrl+Alt+Shift+C | Change colors |
| Ctrl+Alt+Shift+A | Put your apps in their places. Again to put them back |
| Click an app name | Open it |
| `acidrain --style` / `--undo` | Theme Windows, Terminal, VS Code and OBS, or restore them |
| `acidrain --autostart` / `--no-autostart` | Start at sign-in |
| `acidrain --quit` | Stop |

## config.json

`~/.acidrain/config.json` is created on first run, and edits apply within a second.

| Key | |
|---|---|
| `primary`, `secondary`, `warning` | Current colors. `presets` lists sets of three |
| `text_font`, `display_font` | Any family in `~/.acidrain/fonts` or installed in Windows. Try `Lexend` for text |
| `motion` | 0 is still, 1 is full |
| `resets` | Extra usage resets: `{"provider": "codex", "at": "2026-12-26T16:00:00-08:00", "note": ""}`. The offset is required |
| `apps` | Launcher entries. `open` takes an ID from `Get-StartApps`, a web address or a path |
| `arrange` | Where Ctrl+Alt+Shift+A puts each app: monitor, and x, y, width, height from 0 to 1 |
| `twitch` | Channel name |

## Privacy

Readings stay on your PC. It connects to GitHub through your own `gh`, to Twitch chat anonymously while you stream, and to OBS on this machine. From AI logs it reads token counts and limit percentages, never prompts or replies.

## Theming

`--style` uses documented Windows settings and window attributes. Nothing is patched or injected. The first run saves your settings and `--undo` restores them.

## Limits

Built for two 2560x1440 monitors. Other 16:9 sizes scale. A third monitor repeats a scene, and a single monitor shows the second one.

## Code

`main.rs` loop, windows and clicks. `scene.rs` panels. `fx.rs` the wall. `sys.rs` sensors. `hist.rs` the 24-hour record. `plan.rs` limits, spend and GitHub. `live.rs` OBS and Twitch. `skin.rs` theming and undo. `arrange.rs` window places. `acidrain --shot DIR --demo` renders the scene without touching your desktop.

## Credits

Code: [Apache-2.0](LICENSE). The wall was made with OpenAI image generation. Fonts are under the SIL Open Font License: [Atkinson Hyperlegible Next](fonts/atkinsonhyperlegiblenext-OFL.txt), drawn by the Braille Institute to keep similar characters distinct; [Lexend](fonts/lexend-OFL.txt), drawn for reading fluency; and [Chakra Petch](fonts/chakrapetch-OFL.txt).
