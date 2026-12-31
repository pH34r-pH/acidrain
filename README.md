# acidrain

[![CI](https://github.com/pH34r-pH/acidrain/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/pH34r-pH/acidrain/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/pH34r-pH/acidrain?color=18d4ff)](https://github.com/pH34r-pH/acidrain/releases/latest)
[![License](https://img.shields.io/github/license/pH34r-pH/acidrain?color=18d4ff)](LICENSE)

A live Windows 11 desktop between your wallpaper and your icons. Choose the Classic waterfront, switch to the Netrunner terminal, or arrange the same panels into your own desktop.

![Netrunner with a projected cube, telemetry and usage blades](docs/netrunner.png)
![Monitor 1: monuments across the water](docs/monitor-0.png)
![Monitor 2: your machine, and the shore behind it](docs/monitor-1.png)

*Every number in these pictures is invented.*

It is one small Rust program. It creates no GPU context, uses no plugins, and pauses animation on a covered monitor. The painted scene loads directly from its plates. It skips the 3D skyline renderer and reuses drawing buffers for motion and audio.

## Install

Download the zip from [Releases](https://github.com/pH34r-pH/acidrain/releases), unpack it, and run:

```powershell
powershell -ExecutionPolicy Bypass -File install.ps1 -Autostart
```

Add `-Style` to theme Windows too. To build from source, clone the repo and run the same command; you need [Rust](https://rustup.rs) and the Visual Studio C++ build tools. `install.ps1 -Uninstall` removes it.

## Choose a desktop

Click the gear by Usage or the launchers, then choose **Classic** or **Netrunner**. Press **Ctrl+Alt+Shift+L** to cycle through valid layouts, including your own. The selection survives sign-in. Classic is the default. Netrunner projects a translucent cube in a perspective grid, with live readings on glass panels. The room stays cached while four layers rotate independently above a slowly turning base. The rear glass, grid and edges fade as each layer turns. Bass pulses the base and core. Mids and highs change the glass motion and ring highlights. It listens to speaker output only. Set `motion` to 0 or turn off Windows animation effects to freeze it. Classic keeps its spectrum bars.

Netrunner puts Services below Session on the first display and Telemetry on the second display, which is also the single-monitor view. Existing layout files are preserved on upgrades. To refresh an older copy, back it up, remove `~/.acidrain/layouts/netrunner.json` and restart acidrain.

### Make a layout

Choose **Open layouts folder** from the gear. Copy `netrunner.json` to `focus.json`, then open the copy in a text editor. Use letters, digits, underscores and hyphens for the filename. Choose **focus** from the gear. Saving the active file updates the desktop. A bad edit leaves the last working layout visible and writes the error to `~/.acidrain/acidrain.log`.

This example puts two floating panels and an audio strip on every display.

```json
{
  "screens": [{
    "background": "cube",
    "panels": [
      { "panel": "machine", "offset": [48, 96], "title": "SYSTEM" },
      { "panel": "usage", "anchor": "top_right", "offset": [-48, 96], "scale": 0.9, "title": "USAGE" },
      { "panel": "spectrum", "anchor": "bottom" }
    ]
  }]
}
```

- Screens run left to right and repeat when there are more displays than entries. At the top level, `single` selects a one-based screen for a single monitor. Both bundled layouts select screen 2.
- Backgrounds are `city_left`, `city_right` or `cube`. Panels are `clock`, `apps`, `chat`, `machine`, `services`, `usage`, `alerts`, `github` and `spectrum`. Omit any you do not need. Chat appears while streaming, and GitHub appears after a successful sync.
- Anchor at `top_left` (default), `top`, `top_right`, `left`, `center`, `right`, `bottom_left`, `bottom` or `bottom_right`. Offsets move right and down in a 2560 by 1440 design area. Use negative offsets to move left and up.
- `scale` ranges from 0.25 to 4. A `title` adds a glass frame and a 44-unit header. Keep panels inside the design area without overlap. The spectrum takes `reverse` instead of a title. Use at most one per screen.
- `group` on apps or alerts selects entries with that `monitor` number in your launcher settings. Defaults are 1 for apps and 2 for alerts.

To preview with synthetic data, run `acidrain --shot shots --demo --pair --layout focus`. Use `acidrain --layout focus` to save the selection. Neither command needs a new build. Missing bundled layouts are restored at startup. Existing files are preserved.

## The Classic scene

![The scene in motion](docs/motion.gif)

**The far shore.** Each company is a monument in its own style and colors, with no names. Left to right is the true compass bearing from where you are looking. Depth is one-way light time along real backbone and submarine cable routes, simplified. Size follows market cap, from a snapshot taken on 26 December 2026. Office lights come on and go out over the working day in each company's own time zone. Beyond that they barely move.

**The rig**, in the second color, is your machine, and most of the motion is here:

| Light | Reading |
|---|---|
| Two thin bars in each gap | One CPU core and its two threads |
| Two tall columns | GPUs: the fill is memory, and climbing light is load |
| The waterline | Memory in use |
| Platters | Disk. Light slides out for reads and in for writes |
| Mast | Network. Light climbs for uploads and descends for downloads |
| Traffic to the shore | Open TCP connections by app, grouped by the app’s publisher |
| Rain | Memory paging |
| Bars at the bottom | Sound, with bass meeting at the gap between monitors |

Trails use the owning process as a hint. They show activity from dedicated apps such as Codex or Claude. The destination is unverified, and general browsers, editors and Git clients are excluded.

A part takes the warning color when it runs hot or memory runs low. The faint sheets sliding in the sky are atmosphere, not data. `motion` turns them down, and they stop if Windows animations are off.

**Painted or generated.** The scene comes as a painting, one set of plates per monitor in `~/.acidrain/plates`, with the live lights drawn on top. It is laid out for the northwest coast of the US. Rename that folder and restart to get the generated scene, which is laid out for your own `home`.

To paint your own, use `acidrain --shot DIR --bare --pair` to create two full-size generated templates. This ignores any existing artwork. Each monitor needs `left-dark.png`, `left-lit.png` and `left-mask.png` (or `right-`): the scene with offices dark, the same scene with offices lit, and white where something solid should hide traffic. Leave out `home.json`, or set it to the place you painted from.

## The panels

- **Usage** follows T3's used or remaining preference. Each provider shows its windows together (for example, OpenCode 5h, 7d and 30d), plus 28 days of tokens. Timed limits show the local reset date and time alongside a live countdown. A window marked **due** is waiting for a fresh reading. Custom sources such as LeanCTX show their savings and tool breakdown underneath. Click the heading to page through additional feeds and the forecast.
- **Usage forecast** shows percent used, history and projected pace. The window expected to run out first gets the large number. Otherwise the longest window leads. The planner warns if your allowance may run out early. When you list an extra reset it estimates how much would go unused.
- **$/day** over 3, 7, 14 and 28 days, at API prices. That is a value, not a bill.
- **GitHub** contributions, private ones included, and issues opened against closed. This panel appears after the first successful sync. If GitHub is unavailable, the other meters continue updating.
- **Services.** The left Netrunner display shows up to 18 services per page. Click the summary to cycle pages. The list follows the services array in your settings.
- **Machine.** Each strip shows the last 24 hours. A thin tick marks the median and a bright block glides to each new reading over half a second. Numbers update immediately. Set `motion` to 0 or disable Windows animation effects for instant movement. Click any strip to toggle mean and mode markers. Missing GPUs are hidden.
- **Act on.** Only things that need you.
- **Stream.** Click once to arm Start or End, then click again within four seconds to confirm. A change in OBS status cancels confirmation. Twitch chat follows the channel in your settings while live.

![Monitor 1 while streaming](docs/monitor-0-live.png)

Panels fill in from what you have. Nothing here needs an API key.

| Panel | Needs |
|---|---|
| Usage windows and savings | [T3 Code](https://t3.codes) with `t3 usage limits` and your configured sources |
| Tokens and $/day | `t3 usage tokens` for the last 28 UTC days |
| GitHub | [`gh`](https://cli.github.com), signed in |
| NVIDIA GPU utilization, temperature, fan speed and board power | NVIDIA NVML and a card supporting the corresponding query |
| Integrated Radeon utilization, temperature and shared memory | Windows DXCore and a driver supporting the corresponding query |
| CPU package temperature and power | Optional AMD Ryzen Master SDK helper below |
| Liquid temperature and pump speed | NZXT Kraken 2023 (USB 1e71:300e), queried directly |
| Stream | OBS with its WebSocket server on, and `twitch` set |

### Hardware and energy

In either layout, the machine panel overlays power in amber on 24 hours of utilization. Each line uses the watt range in the legend, with the same 15-minute buckets as the filled utilization graph. A tilde marks estimated live watts. Missing temperatures show dashes and never trigger heat alerts. GPU fan speed is a percentage. The Kraken reader sends only a status request and leaves fan, pump and screen settings alone. It skips queued USB notifications and retries a missed reply for up to ten seconds before showing dashes.

**Integrated Radeon graphics** appear after the NVIDIA rows in both layouts. With two NVIDIA cards, look for GPU2 Radeon. AcidRain numbers these rows independently of Task Manager. Utilization tracks the busiest engine between samples. A dash means no measurement yet, while 0% means idle. Shared memory shows resident system RAM. The Radeon temperature comes from the graphics adapter and is separate from the CPU reading. No elevated helper is needed for the Radeon. AcidRain leaves out a separate fan and wattage line because the integrated GPU shares cooling and package power with the CPU.

**Optional Ryzen access**. With the AMD Ryzen Master SDK CLI and driver installed, run the normal installer with -Ryzen from a non-elevated shell. Accept the single Windows administrator prompt for the reader. The desktop stays at standard privileges. The reader is a separate windowless Rust program under Program Files. It starts with the signed-in user, polls AMD only while the desktop is running and publishes reader status, a timestamp, package temperature and PPT to HKCU\Software\AcidRain. The reader waits for the Ryzen Master driver to be running before invoking the SDK. If the power table is unavailable, the reader queries CPU temperature separately. The last good reading expires after 15 seconds even during retries. Run the Status command below to check the reader and sample freshness. Without it CPU watts follow the utilization model and CPU temperature stays blank.

For a desktop already configured to start at sign-in, use these commands from the release or built repository. Run the first once. Task Scheduler lists the reader as AcidRain Ryzen followed by the account name. Remove it before uninstalling the desktop, or run install.ps1 -Uninstall -Ryzen to remove both.

~~~powershell
.\tools\Manage-Ryzen.ps1 -Action Install
.\tools\Manage-Ryzen.ps1 -Action Status
.\tools\Manage-Ryzen.ps1 -Action Remove
~~~

**Since boot** estimates energy and cost for the PC tower. The daily figure projects the current draw over 24 hours. CPU, RAM and the first two NVIDIA GPUs are itemized. Other includes the motherboard, storage, cooling, additional NVIDIA GPUs, PSU losses and sleep. The PC estimate excludes displays and does not add separate taxes or household base charges. Click the panel to see how many hours were inferred and which sensors are present.

The counter checkpoints kWh in ~/.acidrain/energy.json every minute and on clean exit. The Windows boot identifier resets it on reboot. Awake time and sleep are tracked separately. The first run and long gaps use mean watts from available history in that portion of the boot (up to 24 hours), or idle estimates if empty. Older utilization records are converted with the linear idle-to-full model. AcidRain imports earlier history into history-v3.bin, preserving the existing charts and leaving gaps before integrated GPU sampling began. The original history.bin format used Radeon temperature as a CPU proxy, so the importer discards those CPU readings. Historical overlays can include modeled values even when live watts are measured.

**Local pricing**. On startup, acidrain asks Windows for an already-permitted location and matches it against bundled US ZIP areas and [2025 utility data](rates/NOTICE.md) locally. No coordinates go to an external geocoder or into the cache. Location and ZIP boundaries are approximate. The statistics view includes the ZIP. When OBS reports a live stream both the ZIP and utility name are hidden. Click the amber utility line to cycle between possible providers. The choice is saved in power.utility. When there is no match, kWh still accumulates and costs show dashes.

Most rates are historical bundled residential utility averages, which may include fixed charges. For [Snohomish PUD](https://www.snopud.com/account/about-my-bill/rates/electric/), the April 2026 Schedule 7 estimate is $0.10613/kWh less the $0.000318 BPA credit. A numeric usd_per_kwh overrides all lookup. A five-digit zip string overrides Windows location. Either override skips the Windows location query at startup. Set a field to null to restore automatic selection. Changing the price reprices all kWh for this boot.

**Power supply**. The default fixed efficiency is a tunable estimate. If you know the supply, set psu_watts to its rated output and psu_rating to standard, bronze, silver, gold, platinum or titanium. The model interpolates [80 PLUS desktop minimum efficiencies at 115 V](https://www.clearesult.com/80plus/80plus-psu-ratings-explained) and holds the nearest endpoint outside the tested load range. If you have lab results for your model, set `psu_curve` to an array of pairs such as `[[100, 0.88], [250, 0.91]]`. Each pair gives DC output in watts and efficiency as a fraction. Use at least two points in increasing watt order. A valid curve takes priority over the rating and uses the nearest endpoint outside its range. Changes apply to new samples and preserve energy already counted. A plug-in power meter can help calibrate the system. Example settings in ~/.acidrain/config.json follow.

~~~json
{
  "power": {
    "usd_per_kwh": null, "zip": null, "utility": null,
    "psu_watts": null, "psu_rating": null,
    "cpu_idle_w": 28, "cpu_full_w": 200,
    "gpu_idle_w": 7, "gpu_full_w": 150,
    "ram_w": 8, "platform_w": 35,
    "psu_efficiency": 0.90, "sleep_w": 3
  }
}
~~~

### T3 refresh and recovery

The background collector checks T3 at startup and every five minutes. Changes to T3's provider, source or display settings also trigger a refresh. Add or remove feeds in T3 without rebuilding acidrain. The collector uses the local T3 CLI, so credentials stay with T3. The desktop cache stores display labels, readings and history. When several accounts share one driver total, only one row gets those tokens.

If T3 is unavailable after a successful sync, acidrain marks the last snapshot as cached. If one custom source fails, its last readings can remain marked as cached for up to a day while it stays enabled. A successful refresh drops removed sources. Without a T3 snapshot the original local Codex, Claude and Antigravity readers and usage cache are still available.

Panels render into temporary software bitmaps. A lost Direct2D target gets one immediate retry. If drawing still fails, other panels continue updating and acidrain retries on the next refresh.

## Add a meter

Any subscription, API or local model can be a meter. Put a JSON file in `~/.acidrain/meters/`, or list a command in `meters` that prints the same thing. Only `id` is required:

```json
{
  "id": "newai", "name": "New AI", "nation": "Alphabet",
  "windows": [{"name": "month", "used": 61, "resets_at": 1798700000, "hours": 720}],
  "days": {"2026-12-26": {"usd": 2.5, "tokens": 9000}}
}
```

`used` is a percentage and `hours` is the length of the window. `nation` labels the provider in the meter data. acidrain keeps the history and works out pace, warnings and burn rate. A meter with a built-in id (`codex`, `claude`, `antigravity`, `local`) adds to it. `names` renames any meter.

## Controls

| | |
|---|---|
| Click a gear or press Ctrl+Alt+Shift+S | Choose a layout, open the layouts folder or change the theme color |
| Ctrl+Alt+Shift+L | Cycle through layouts |
| Ctrl+Alt+Shift+C | Choose the desktop and Windows theme color. OK generates the complementary accent and enables system styling. Cancel keeps the current palette |
| Click the Usage heading | Cycle through usage and forecast pages |
| Ctrl+Alt+Shift+A | Put your apps in their places. Again to put them back |
| Click an app name | Open it |
| Click a machine strip | Show or hide the mean and mode alongside the median |
| `acidrain --style` / `--undo` | Theme Windows, Terminal, VS Code and OBS, or restore them |
| `acidrain --autostart` / `--no-autostart` | Start at sign-in |
| `acidrain --quit` | Stop |

## config.json

`~/.acidrain/config.json` is created on first run. The desktop checks for edits every second. If the file is incomplete or invalid, it keeps the last valid settings and logs the problem in `~/.acidrain/acidrain.log`. Palette changes cannot overwrite an invalid file.

| Key | |
|---|---|
| `layout` | Layout filename without the extension, such as `classic` or `netrunner` |
| `primary`, `secondary`, `warning` | The picker pairs opposite hues, or contrasting grays for neutral colors. It preserves the warning color |
| `text_font`, `display_font` | Any family in `~/.acidrain/fonts` or installed in Windows. Try `Lexend` for text |
| `house_colors` | 1 gives companies their own colors, 0 paints them all in `primary` |
| `home` | Latitude and longitude the generated scene is seen from. Los Angeles by default; a city is close enough |
| `motion` | 0 is still, 1 is full |
| `meters`, `names` | See above |
| `resets` | Extra usage resets: `{"provider": "codex", "at": "2026-12-26T16:00:00-08:00", "note": ""}`. The offset is required |
| `apps` | Launcher entries. `open` takes an ID from `Get-StartApps`, a web address or a path |
| `arrange` | Where Ctrl+Alt+Shift+A puts each app: monitor, and x, y, width, height from 0 to 1 |
| `twitch` | Channel name |

## Privacy

Readings stay on your PC. It connects to GitHub through your own `gh`, to Twitch chat anonymously while you stream, and to OBS on this machine. From AI logs it reads token counts and limit percentages, never prompts or replies.

## Theming

Choosing **Theme color (desktop + Windows)** from the gear applies the palette to the current Windows user, including dark mode, Start, taskbar, title bars and borders. It also updates the supported Terminal, VS Code and OBS theme settings. Programs that draw their own controls may ignore Windows colors or need a reload. Changing layouts alone leaves system styling unchanged.

`--style` applies the current palette. Use `--undo` to turn off styling and restore saved settings. Choosing a new theme color enables styling again. Nothing is patched or injected. Before making persistent changes, acidrain saves a recovery record at `~/.acidrain/undo.json`. Undo restores only values still owned by the theme and keeps later customizations. Terminal and VS Code files must be valid JSON without comments. If recovery fails, check `acidrain.log`, fix the reported problem, then retry `--undo`. Keep the recovery file until this succeeds.

## Local services

The services panel is read-only. Add a `services` list to ~/.acidrain/config.json. Use one source per row. Edits take effect without restarting. The default list tracks AcidRain itself.

```json
{
  "services": [
    { "name": "Model API", "port": 8080 },
    { "name": "Desktop", "process": "acidrain" },
    { "name": "Build worker", "task": "Build worker" },
    { "name": "Database", "container": "db" }
  ]
}
```

- A TCP port is live if Windows lists a listener on any local address. Its metrics cover the owning processes, counting each PID once. A listening socket does not guarantee a healthy API.
- A process name matches all running instances, with or without .exe. A scheduled task uses its Task Scheduler path and includes its worker processes.
- A container uses its exact local Docker name. Only the local docker_engine pipe is queried. A stopped or missing container shows offline. Unavailable monitoring data shows unknown. A dash means a rate needs another sample.
- CPU is a percentage of total host CPU capacity. Windows RAM is the private working set. Docker RAM excludes inactive file cache when available. Windows I/O includes file, device and network reads and writes. Docker I/O is block reads and writes. Host Disk shows separate volume read and write rates across the PC.
- Samples refresh roughly every three seconds while the desktop is visible. No services are started or stopped. Rows can share a process, so avoid adding their numbers together.

On an existing Netrunner layout, insert `{ "panel": "services", "offset": [18, 410], "title": "02  /  SERVICES" }` below the clock on the first screen. Existing layout files are preserved on upgrades.

## Limits

The bundled scenes target 16:9 monitors. Panels fit the available work area and clear a visible taskbar. On tall or very wide displays, adjust the anchors and scale in a copy of the layout. Different layouts share the same readings, theme and launcher list.

## Code

`main.rs` loop, windows and clicks. `layout.rs` profiles and placement. `scene.rs` panels. `cube.rs` software projection. `city.rs` the scene. `forms.rs` the monuments. `world.rs` companies, cables and distances. `sys.rs` sensors. `hist.rs` the 24-hour record. `plan.rs` limits, spend and GitHub. `usage.rs` T3 usage feeds. `t3.rs` legacy database fallback. `palette.rs` color picker. `live.rs` OBS and Twitch. `skin.rs` theming and undo. `arrange.rs` window places. `acidrain --shot DIR --demo` creates the directory and renders demo images without touching your desktop. Add `--pair` for two 2560 × 1440 views independent of monitor setup.

## Credits

Code: [Apache-2.0](LICENSE). Market caps are from companiesmarketcap.com. Fonts are under the SIL Open Font License: [Atkinson Hyperlegible Next](fonts/atkinsonhyperlegiblenext-OFL.txt), drawn by the Braille Institute to keep similar characters distinct; [Lexend](fonts/lexend-OFL.txt), drawn for reading fluency; [Space Grotesk](fonts/spacegrotesk-OFL.txt), [IBM Plex Mono](fonts/ibmplexmono-OFL.txt) and [Chakra Petch](fonts/chakrapetch-OFL.txt).

The plates were made with an AI image generator. Company monuments are original designs. acidrain is not affiliated with or endorsed by any of them.
