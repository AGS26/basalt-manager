# Basalt Manager

An unofficial, lightweight desktop manager for the [Basalt](https://basaltllm.com) local inference server.
Start and stop Basalt, see whether it is up and where, pick the launch settings, and let it measure the best ones for
your machine — without a terminal.

Basalt's own web console (served by Basalt while it runs) stays the place for deep monitoring; Basalt Manager handles
the process around it: launching, stopping, configuration and status at a glance.

> Status: v0.3, Windows 10/11 x64. Linux (Fedora, Arch-based) is planned: the core is portable and
> `cargo check --target x86_64-unknown-linux-gnu` passes, but the tray and single-instance parts are still stubs there.

## Features

- **Start / stop** in one button. Stopping first unloads the model cleanly (Basalt saves its expert profile), retries
  while Basalt is busy, then closes the process tree. Only processes whose executable lives in the configured Basalt
  folder are ever closed.
- **Status**: stopped / loading (with %) / running, the server URL and the API URL with copy buttons, and optionally live
  data from `/v1/status` (model, context, uptime, last decode/prefill speed, VRAM, GPU temperature and power, RAM).
- **Launch settings** as controls: a snapping context slider and dropdowns for KV cache, drafter, port and vision, each
  with a "?" explaining what it does and when to pick each value.
- **More settings when you need them**: the main window has the most useful ones (also memory reserves, experts in RAM,
  concurrent requests, network access, unloading the model when idle); Settings → Advanced has the rest (checkpoints,
  expert profile, conversations kept in RAM or on disk, alias, API key…). Anything else goes in "Extra arguments", checked
  against the options your Basalt version lists.
- **Memory amounts are sliders** sized to your computer, with the exact value editable beside them ("700", "2 GB", "128K").
  The dots on the bar are the default and recommended values, and it sticks to them.
  In grey, Basalt's own default; clear the value or double-click the bar to go back to it.
- **Memory use** before starting: VRAM and RAM by parts (fixed, experts, conversation), how many experts would be left on
  the SSD, and a warning if the chosen context does not fit. It follows the settings as you change them, is corrected with
  each real start and, while Basalt runs, shows the split Basalt reports.
- **Auto**: applies recommended settings — estimated instantly from the hardware (VRAM, RAM), or measured by the test.
- **Test**: starts Basalt with several drafter × KV-cache combinations, measures the generation speed of each with fixed
  prompts and keeps the best as Auto's recommendation (~5 min). Click the progress bar to stop it.
- **System tray**: closing the window while Basalt runs can minimize to the tray, quit and stop Basalt, or quit and leave
  Basalt running (Settings → Advanced).
- **Settings view** (gear): the other launch settings, context limit (128K…1M), close behaviour, installation paths, language,
  about. Tabs and card stay in place; only the card's content scrolls.
- **Updates itself**: looks for a new version at startup (can be turned off in Settings → About). An arrow next to the
  window buttons downloads it, a thin line shows the progress and "Update" restarts the app into it. Basalt keeps running
  meanwhile.
- **Command line** in the same executable: `Basalt.exe start | stop | status | args | test`.
- Dark, frameless window in the style of Basalt's website, with Windows 11 acrylic and rounded corners.
- English and Spanish UI: automatic (Spanish systems get Spanish, everything else English) or chosen in
  Settings → Installation, applied at once.

## Designed to survive Basalt updates

The app hard-codes nothing about Basalt beyond its most stable surface:

- **Launch flags are data, not code**: every setting in `basalt-manager.json` names its flag and values. A renamed flag
  is a JSON edit, not a new build.
- At run time the app reads `basalt --help` and `basalt serve --help`. A setting whose flag the installed Basalt does not
  list is skipped and marked "not supported". If the help cannot be read, nothing is filtered.
- "Is it up?" uses `/health` and falls back to the OpenAI-standard `/v1/models`.
- `/v1/status` is read as generic JSON through dotted paths that are also in the JSON; anything missing shows "—".
- Stopping tries `/unload`, then `/v1/unload`, then closes the processes (with a warning that the profile may not have
  been saved).
- A newer `basalt-v*` folder next to the configured one is offered with one click.
- `Basalt.exe args` prints what the app detects and the exact command line it would run, without starting anything.

## Getting started (Windows)

1. Install a [Basalt release](https://github.com/jesdga95/basalt/releases) and a `.basalt` model pack, following
   Basalt's instructions (CUDA 13 runtime, Python environment).
2. Download the portable zip of the [latest release](https://github.com/AGS26/basalt-manager/releases/latest) and unzip it
   wherever you like (a folder you can write to, so that it can update itself), or build it (below). The executable is not
   signed, so Windows SmartScreen may warn the first time: "More info" → "Run anyway".
3. Run it, open Settings (gear) → **Installation**, and set the Basalt folder, the model file and, if the CUDA runtime is
   not on your `PATH`, the folder that holds its DLLs. Save.
4. Press **Auto** (or run **Test**) and **Start Basalt**.

The configuration is saved as `basalt-manager.json` next to the executable if that file or `portable.txt` exists there
(portable mode; the zip includes `portable.txt`), otherwise in the user configuration folder (`%APPDATA%\basalt-manager\`). See
[`basalt-manager.example.json`](basalt-manager.example.json) for a complete example.

### Main configuration keys

| Key | Meaning |
|---|---|
| `basalt_dir` | Basalt release folder (the one that contains `bin/`) |
| `model`, `model_flag` | Model pack, and the flag that passes it (`--model`; empty = positional) |
| `env_path_prepend` | Folders added to `PATH` for the Basalt process only (e.g. CUDA runtime DLLs) |
| `log_dir` | Where Basalt's output is written (`<basalt_dir>/logs` if empty) |
| `options` | The launch settings shown in the UI: `key`, `label`, `flag`, `value` (empty = Basalt's default, nothing is passed), `choices` (each may carry its own `args`), `widget` (`slider`, `range`, `number`, `file`, `save`), `limit`, `help`, `group`, `default_hint`. An option of your own is shown in the main window |
| `extra_args` | Fixed arguments appended to every launch |
| `status_fields` | Data shown from `/v1/status`: `label`, dotted `path`, optional `total_path`, `format` |
| `autotest` | What the test combines (`vary`) and the tie margin (`tie_percent`) |
| `auto` | The current recommendation (written by the app) |
| `memory` | What real starts taught the memory estimate, per model (written by the app) |
| `ui` | `language` (`auto`/`es`/`en`), `backdrop` (`acrylic`/`mica`/`none`), `close_action` (`tray`/`stop`/`leave`), `check_updates`, … |

## Command line

```
Basalt.exe                     opens the window
Basalt.exe start               starts Basalt and waits until the model is loaded
Basalt.exe stop                unloads the model and stops Basalt
Basalt.exe status              shows whether Basalt is up
Basalt.exe args                dry run: what is detected and the command line that would be used
Basalt.exe test                runs the performance test and saves Auto's recommendation
Basalt.exe --settings [tab]    opens the window on Settings (advanced | install | about)
```

Diagnostics: set the environment variable `BASALT_MANAGER_DEBUG` to log every mouse click the window receives to
`%TEMP%\basalt-manager-debug.log`.

### How the memory estimate works

Basalt fills the VRAM with as many experts as fit, so the useful question is not "how full" but where the experts end up:
GPU (fastest), RAM or SSD (slowest). The app reads the size of each part from the header of the `.basalt` file and applies
the rules in Basalt's documentation to the memory that is free now. On Qwen4-35B-A3B it matches real starts within about
1 GiB; other models use the same rules with less data behind them until their first start. It is not shown with several
GPUs.

## Updates and network use

The app talks to the local Basalt server and, to look for updates, to GitHub: it reads the latest release of this
repository at startup (unless turned off) and downloads nothing until you click. The new executable is accepted only if
its SHA-256 matches the one GitHub publishes and it starts; then it takes the place of the old one, which is deleted on
the next start.

## Building

Requires Rust (stable) with the MSVC toolchain on Windows: Visual Studio Build Tools with the C++ workload (for the
linker, the Windows SDK and `rc.exe`, which embeds the icon).

```
cargo test
cargo check --target x86_64-unknown-linux-gnu   # the Linux side compiles
cargo build --release                           # target/release/Basalt.exe
```

## Project layout

```
src/
  main.rs         entry point: window or command-line mode
  cli.rs          start | stop | status | args | test
  config.rs       basalt-manager.json: paths, options as data, status fields
  probe.rs        version, accepted flags (--help), pre-start check, newer installs
  download.rs     HTTPS downloads: resumable, verified with SHA-256
  updater.rs      updates of the app from its GitHub releases
  api.rs          tolerant HTTP client (/health, /v1/models, /v1/status, unload, chat speed)
  launcher.rs     build the command line, start, stop safely, logs
  controller.rs   background thread: polling, start/stop/test commands, state snapshot
  memory.rs       VRAM/RAM estimate from the model file header, corrected with Basalt's own log
  recommend.rs    hardware-based recommendation for Auto
  autotest.rs     the performance test
  i18n.rs         English and Spanish texts
  ui/             egui window (app.rs), theme and fonts (mod.rs), tray (tray.rs)
  platform/       OS-specific code behind the same functions (windows.rs, linux.rs)
tests/fixtures/   real Basalt help output and /v1/status samples used by the unit tests
```

### Publishing a release

Set the version in `Cargo.toml`, commit, and push a tag with the same version (`v0.2.0`). The
[release workflow](.github/workflows/release.yml) tests, builds and uploads the executable and the portable zip to a draft
release; the apps already installed see it once the draft is published.

## License

MIT, © 2026 [Alejandro Gil Segura](https://github.com/AGS26) — see [LICENSE](LICENSE). Basalt's name and honeycomb icon belong to the Basalt project (MIT, © 2026 Jesús Gulfo);
see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). This project is not affiliated with Basalt.
