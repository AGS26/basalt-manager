<p align="center"><img src="assets/magma-256.png" alt="" width="112"></p>

<h1 align="center">Magma</h1>

<p align="center">
An unofficial, lightweight desktop app for the <a href="https://basaltllm.com">Basalt</a> local inference server.<br>
Install it, get a model that fits your computer, find its fastest settings and chat with it. No terminal, no browser.
</p>

<p align="center">
<a href="https://github.com/AGS26/basalt-manager/releases/latest"><b>Download</b></a> ·
<a href="#getting-started">Getting started</a> ·
<a href="#the-chat">The chat</a> ·
<a href="#the-performance-test">The performance test</a>
</p>

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/main-light.png">
  <img src="docs/main-dark.png" alt="Main window: the state of Basalt, the launch settings and the memory they will take">
</picture>

## What it does

- **Installs Basalt from scratch.** It checks whether your computer can run it, suggests a model and leaves Basalt running, all
  in one folder. No administrator rights, and nothing installed in the system except the shortcuts you ask for. [More](#first-installation)
- **Downloads models** from Hugging Face, and says which ones fit in your computer and why. [More](#downloading-models)
- **Starts and stops Basalt** with one button, and shows what it is doing while it loads.
- **Shows the memory before you start**: what goes on the GPU, in RAM and on the SSD with the settings you have chosen.
  [More](#how-the-memory-estimate-works)
- **Finds good settings for you.** *Automatic settings* works them out from your hardware; *Test* measures them. [More](#the-performance-test)
- **Chats with the model**, also about your files or inside a folder of yours. [More](#the-chat)
- **Updates Basalt and itself**, and lets you go back to an earlier version of Basalt. [More](#versions-of-basalt)
- **Stays out of the way.** About 35 MB of RAM with the window open and 5 MB in the tray, so that the memory is left for the
  model (measured on one computer, with Intel graphics; Windows keeps more memory reserved).

In English and Spanish, dark or light, with other colors for color blindness. Up to 0.3.0 it was called *Basalt Manager*, and the
repository keeps that name.

**You need** Windows 10 (1903) or 11, or Linux (x64, beta: see [below](#linux)), an NVIDIA Blackwell card (the RTX 50 series or the
professional ones of its generation) with driver 580 or later (580.95.05 on Linux), and a processor with AVX2.

## Getting started

(On Windows; [Linux](#linux) has its own download.)

1. Download the portable zip of the [latest release](https://github.com/AGS26/basalt-manager/releases/latest) and unzip it
   wherever you like (a folder you can write to, so that it can update itself), or build it (below). The executable is not
   signed, so Windows SmartScreen may warn the first time: "More info" → "Run anyway".
2. Run it and press **Install Basalt**.

If you already have Basalt, open Settings (gear) → **Installation and versions** instead, set its folder and save.
**Versions…** → **Install** prepares what that version lacks (Python, CUDA), and **Download models…** gets a model; if you have
one, set its file. Then press **Automatic settings** (or run **Test**) and **Start Basalt**. If you keep the CUDA DLLs in a folder of your own
that is not on your `PATH`, add it to `env_path_prepend` in `magma.json`.

### Linux

It is a beta, and does the same as on Windows. Download
[`magma-linux-x64.AppImage`](https://github.com/AGS26/basalt-manager/releases/latest/download/magma-linux-x64.AppImage) from the
latest release, leave it in a folder you can write to (so that it can update itself), make it executable (`chmod +x`, or in its
properties) and open it. It keeps its name when it updates itself.

- **It has been used only on KDE Plasma 6 with Wayland** (CachyOS). On GNOME, Hyprland, other desktops and X11 **it has not been
  tested**: it should open, install Basalt and chat, but something may fail there. If you try it, [say how it goes](https://github.com/AGS26/basalt-manager/issues).
- No AppImage manager is needed: the first installation can put Magma in the applications menu. If you use one, such as
  Gear Lever, it works too.
- If it does not open, install `fuse3` from your distribution (`libfuse2` is not needed), or open it with
  `--appimage-extract-and-run`.
- The tray, and opening Magma when you sign in, are only for Plasma with Wayland. Elsewhere, closing the window closes Magma, and
  Basalt can go on running.
- Basalt needs glibc 2.38 or later (Ubuntu 24.04, Fedora 39, Debian 13…) and driver 580.95.05 or later, but not a 615 before
  615.71.09: with those, Basalt repeats its reply without end. The first installation checks all of it.
- The chat cannot take photos with the camera on Linux.

### First installation

The window first checks the graphics card, its driver, the system and the processor, and says what is missing.
With an RTX 40 card it points to [Basalt-Ada](https://github.com/KurrynDev13/Basalt-Ada), an unofficial version for them that the app
does not install yet.

Then it proposes a model: Qwen4-35B-A3B NVFP4, the one Basalt's documentation starts with, if at most a fifth of its experts
would be read from the SSD. If not, one of Basalt's author that fits whole, or the one that would read the least from the SSD.
It depends on the memory free at that moment, and you can choose another.

Two more pages ask how you want to use Magma, with the simple or the detailed window, and whether you want shortcuts on the
desktop and in the start menu (the applications menu on Linux), or Magma in the tray when you sign in. All of it can be changed later in the settings. The total
to download is shown before you accept.

After that it goes on by itself: Basalt, Python and CUDA (about 580 MB), the model, its settings (those of **Automatic settings**) and a first
start. Basalt is tried before the model is downloaded. You can close the window, pause, or go on another day: what is done is
not repeated. *Cancel…* deletes what it downloaded, and nothing else in the folder. Everything is left in one folder:

| In the folder | What it is |
|---|---|
| `basalt-vX.Y.Z-windows-x64` (`-linux-x64` on Linux) | Basalt, one folder per version |
| `env` | [Its Python and CUDA](#versions-of-basalt) |
| `models`, `logs`, `*.prof` | Models, Basalt's output and what it learns about each model |

If port 8080 is taken, the next free one is used. On Windows, if it may run short of virtual memory with the chosen model, the window
says so: Basalt locks RAM, which counts for the page file too. The app does not change it.

## The chat

With Basalt running, the **Chat** button opens a small window to talk to the model. It is also in the tray menu.

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/chat-light.png">
  <img src="docs/chat-dark.png" alt="The chat working in a folder: its files, the changes in one of them and the conversation">
</picture>
<p align="center"><sub>The chat in a folder, with example content.</sub></p>

- **Replies as they are written**, with code, tables and formulas, the context used and the tokens per second. You can stop a
  reply, repeat it or edit your last question.
- **Thinking**: choose how much the model thinks, read what it thought, or ask it to answer now.
- **Files**: images, PDF, Word, Excel, PowerPoint and text. Drop them, paste them, or take a photo with the Windows Camera app.
  Images need a model with vision, and *Vision* turned on. Audio and video are not supported.
- **Workspaces**: one or more folders under a name of your choice. Choose a folder, or drop it on the chat, and it becomes one;
  *Edit* renames it or adds more folders. The model can list, search and read its files and, if you choose *Read and write*, create and change them
  without asking each time. You see the differences beside the chat, and can undo them. It has no tool to delete files or run
  programs, paths outside those folders are refused, and a copy of each file is kept before its first change.
- **Files by hand**: a click on a file of the folder opens it beside the chat, to read it or for a quick correction (*Edit* in the differences
  does the same), and the **+** that appears on it adds it to the message. It is a plain editor: line numbers, undo and Ctrl+S. It keeps the encoding and the line
  breaks of the file, asks before losing anything, and only shows what it could not save as it was, or files over 256 KB.
- **Git** of the workspace, if it is installed: the branch, in orange with uncommitted changes, and from there a commit, another
  branch or starting git in the folder (with *main* or *master*, as set in Settings → Chat). You do it, not the model.
- **Another model or context** without leaving: click the name of the model. Basalt restarts, and you choose whether to keep the
  chat, knowing how much of the new context it takes.
- **When the context is almost full**, the model can sum up the chat to continue in a new one.
- **Export** a chat as a web page or as Markdown, without the thinking and with only the names of the files, and **import** it
  from the history, also on another computer. Its tokens are counted first: it is refused if it does not fit in the context.
- **Privacy**: the chat only talks to your Basalt. Chats are saved on your disk, without encryption, in the folder `chats` beside
  `magma.json`. Turn that off in Settings → Chat, or use an incognito chat, which Magma does not save.

## The main window

It has two modes, chosen in the first installation or in Settings → Application. **Simple** is a small window with what is needed to
use it: the model, the main button, the memory and the automatic settings; the launch settings are in Settings → Launch. **Detailed** adds the launch settings, and is the one
described here.

- **Model**: change it next to the status, among the ones on your disk. Each one keeps its own settings and test result, and
  starts with the recommended ones the first time. If Basalt is running, it restarts after asking.
- **Launch settings**: the most useful ones are in the main window, each with a "?" that explains it; the rest are in
  Settings → Basalt. Anything else goes in *Extra arguments*, checked against the options your Basalt lists.
- **Memory sliders** are sized to your computer, and you can type the exact value beside them ("700", "2 GB", "128K"). The dots
  are the default and recommended values. In grey, Basalt's own default: clear the value or double-click the bar to go back.
- **Automatic settings** applies the recommended ones: estimated from your hardware, or measured by the test. The memory options are
  worked out from the memory free at that moment.
- **Stopping** first unloads the model, so that Basalt saves its expert profile, and then closes it. Only processes that run
  something of the Basalt folder are ever closed.
- **Closing the window** while Basalt runs can leave Magma in the tray, stop Basalt, or quit and leave Basalt running
  (Settings → Application). On Linux the tray is only for Plasma with Wayland: elsewhere, closing the window closes Magma.
- **Server data** (off unless you turn it on): uptime, speeds, VRAM, GPU temperature and power, RAM. For deep monitoring, *Open
  browser* opens Basalt's own web console.

## The performance test

The fastest settings depend on the computer: a lighter drafter or a smaller KV cache leaves more experts on the GPU, which
may or may not make up for what it gives up. The **Test** button (or `Magma.exe test`) measures it with your own model
and hardware instead of guessing. Basalt must be stopped; it takes about 5 minutes and can be cancelled by clicking the
progress bar.

The first time you start a model, Magma offers the test, with the free RAM there is: close what you will not use while Basalt is open. You can run it, start
without it, or cancel. After that test, the results let you apply them and start in one step.

When you start that model with a different Basalt version, Magma offers the test again if there are settings to
compare. **Start without it** skips the offer for that model and version. Cancelling leaves the choice open.
Returning to a version with a saved test or a previous skip does not prompt again. If changing versions restarts
Basalt, the question waits until your next manual start. For models used before version tracking, Magma takes
the first detected release as a starting point without assigning it to old results.

**What it compares.** On Qwen4, four combinations: drafter (DFlash 2 or MTP) × KV cache (`int8` or `nvfp4`). Models
without those options are compared with the KV formats they have. Everything else stays as
in your settings, except the memory options, which are set to the calculated ones so that a leftover value does not spoil
the measurements.

**What it does with each one:**

1. Starts Basalt and waits until the model is loaded (the *load* time in the results).
2. Sends a one-word request that is not measured, so that the first-use work is out of the way.
3. Sends two fixed prompts, at temperature 0 and without reasoning: a Python function to write (up to 400 tokens, *code*)
   and an explanation of about 250 words (up to 350 tokens, *prose*). They behave differently: drafters guess code better.
4. Reads the generation speed Basalt reports for each one (tokens per second, without the time to read the prompt) and
   stops it cleanly. The result is the mean of both.

The first combination runs twice and its better result counts, because it starts with the system's file cache still cold.

**A second phase, only with RAM to spare.** If the calculation says that the model's n-gram table fits in RAM with every
expert, the winner is tried with the table in RAM and on the SSD, and the change is kept only if it is clearly faster. On a
computer where it does not fit the test skips it: there it makes Basalt several times slower.

**How the winner is chosen.** The fastest one, unless a preferred one is within the margin of error (5 % by default): then
the preferred one wins, that is, `int8` over `nvfp4` (more precise) and DFlash 2 over MTP (Basalt's default). The same
combination can vary by that much between two runs, so a smaller difference means nothing.

**What you get.** A window with the speed of each combination, the reason for the recommendation and the settings that would
change, to apply them or close it without changes. **Automatic settings** uses the test for the selected model and
detected Basalt version, even when you switch back to an older release. Without a match it estimates settings from
the hardware. Switching versions alone does not apply the recommendation.

`Magma.exe --results` shows the matching test. If the versions differ or either version is unknown, the latest test
for that model is available for viewing only.

**What it does not measure.** Answer quality, the speed of reading long prompts, long conversations or several requests at
once. The free memory matters too: close what you do not usually have open, and repeat the test if you change the model,
Basalt's version or the memory of the computer. The other memory options are calculated, not measured: keeping part of the
conversation in RAM, for example, only pays off when it does not fit in the VRAM (on an 8 GB card it cost 20-35 % of the
speed when it was not needed), and a VRAM reserve of 256, 512 or 700 MB made no measurable difference.

What is combined can be changed in `magma.json`: `autotest.vary` (every combination of these values, in order of
preference), `autotest.then` (tried one by one on the winner) and `autotest.tie_percent`.

### How the memory estimate works

Basalt fills the VRAM with as many experts as fit, so the useful question is not "how full" but where the experts end up:
GPU (fastest), RAM or SSD (slowest). The app reads the size of each part from the header of the `.basalt` file and applies
the rules in Basalt's documentation to the memory that is free now. On Qwen4-35B-A3B it matches real starts within about
1 GiB; other models use the same rules with less data behind them until their first start. It is not shown with several
GPUs. While Basalt runs, the VRAM and the RAM in use are read every second.

With Gemma 4 and Inkling 2, Basalt fills the RAM down to its reserve (2 GB) and then needs more for the first requests; below
the reserve for 10 seconds it stops every request with "RAM low". When the RAM is short for that, the app adds to the start a
smaller `--checkpoint-pool-mib` and, with Gemma, `--resident-budget-gib`, worked out from the RAM free at that moment: part of
the experts is read from the SSD, but it keeps answering. With Qwen4 that limit is only added when the RAM is tight and you
set a *RAM reserve* under 2 GB: without it Basalt would close at the end of the load ("RAM ran out loading"). If you set
*Experts RAM* yourself, yours is used. Inkling cannot leave experts on the SSD: if they do not fit in the RAM it does not
start, and the app says how much is missing.

## Downloading models

- **Does it fit?** The app reads the first 64 KB of each file, which say how big each part is, and applies the
  [memory estimate](#how-the-memory-estimate-works) with your settings and the memory free now. *Fits*: all of it goes to
  the GPU and the RAM. *Tight*: part of the experts is read from the SSD, or the context has to be shorter. *Too big*: there
  is not enough VRAM for what must be there, or more than half of the experts would be read from the SSD.
- **Dense or MoE.** In a mixture of experts only the *active* parameters work on each token, so they tell the speed, and the
  experts that do not fit in the GPU can wait in RAM. A dense model works whole and has to fit in the GPU. The figures are
  those its authors give; Inkling 2 Mini runs some layers three times, which counts as 5.4B active.
- **Downloads** go on if the window is closed, continue after a cut or another day, and the file only gets its name once its
  SHA-256 matches the one Hugging Face publishes. The free space is checked first. One at a time.
- **Changing the model** keeps the settings of the previous one (context, KV cache, drafter, vision, expert profile, alias
  and the result of the test) for when you go back to it. A model used for the first time starts with
  the recommended ones, and the lists, the automatic settings and the test only offer what it takes.

## Versions of Basalt

The arrow next to the window buttons says when there is a new version. It opens the window (also in Settings → Installation
and versions → **Versions…**) with the published and the installed versions and the release notes: first what changes for those who already
use Basalt, then the highlights.

- **Installing** downloads the release, checks it against the SHA-256 GitHub publishes, unpacks it apart and starts it once.
  Only if it answers does it get its folder, beside the others. A cut or an error leaves the installation you had as it was,
  and the download goes on from where it stopped. It can be done while Basalt runs.
- **Changing** is automatic if Basalt is stopped and the new version takes all your settings. If not, it waits with a **Use**
  button, which restarts Basalt after asking. Going back is the same button on the old version: settings are kept.
- **Python and CUDA.** A Basalt release brings neither. They are kept once for all the versions in `env`, beside them, and
  nothing is installed in the system:

  | In `env` | What it is | Download |
  |---|---|---|
  | `uv-*` | [uv](https://docs.astral.sh/uv/), the tool Basalt's documentation uses to make its Python environment | 16 MB |
  | `python` | A private Python | 22 MB |
  | `packages-*` | The packages a version pins (`uv.lock` or `requirements.txt`). Another set gets another folder, so the previous version keeps working | 21 MB |
  | `cuda` | cuBLAS and the CUDA runtime, from NVIDIA's packages on PyPI | 436 MB |
  | `msvc` | Only on Windows, if it does not have it: the Visual C++ runtime, without which Basalt does not start. Microsoft's own files, from the `msvc-runtime` package on PyPI | 2 MB |

  What you already have is used: a version with its own `.venv` keeps it, and CUDA libraries found inside a version are
  shared without downloading or copying them (hard links, so they stay if that version is deleted).
- **Deleting** a version is always up to you. The one in use cannot be deleted, nor one with your models or settings inside.
- The whole folder can be moved: set the new Basalt folder and press **Install** to make its environment again.

## Designed to survive Basalt updates

The app hard-codes as little as possible about Basalt beyond its most stable surface:

- **Launch flags are data, not code**: every setting in `magma.json` names its flag and values. A renamed flag
  is a JSON edit, not a new build.
- At run time the app reads `basalt --help` and `basalt serve --help`. A setting whose flag the installed Basalt does not
  list is skipped and marked "not supported". If the help cannot be read, nothing is filtered.
- What each known model accepts (KV formats, longest context, drafters) is built in, from Basalt's documentation. It only
  narrows the lists and what the automatic settings propose: a model the app does not know starts with Basalt's own defaults.
- "Is it up?" uses `/health` and falls back to the OpenAI-standard `/v1/models`.
- `/v1/status` is read as generic JSON through dotted paths that are also in the JSON; anything missing shows "—".
- Stopping tries `/unload`, then `/v1/unload`, then closes the processes (with a warning that the profile may not have
  been saved).
- Before a new version of Basalt takes its place, it is started to check that it answers, and the settings you use that it
  does not take are named.
- `Magma.exe args` prints what the app detects and the exact command line it would run, without starting anything.

## Configuration file

The configuration is saved as `magma.json` next to the executable if that file or `portable.txt` exists there
(portable mode; the zip includes `portable.txt`; settings saved as `basalt-manager.json` by older versions are copied), otherwise in the user configuration folder (`%APPDATA%\magma\` on Windows, `~/.config/magma/` on Linux). On Linux the
executable is the AppImage, so `portable.txt` goes beside it. See
[`magma.example.json`](magma.example.json) for a complete example.

| Key | Meaning |
|---|---|
| `basalt_dir` | Basalt release folder (the one that contains `bin/`) |
| `model`, `model_flag` | Model pack, and the flag that passes it (`--model`; empty = positional) |
| `env_path_prepend` | Folders added to `PATH` for the Basalt process only (e.g. CUDA runtime DLLs). Written when installing or changing the version; folders of your own go here too |
| `python` | Python that runs Basalt's server, passed as `--python` (empty = the `.venv` in Basalt's folder). Written when changing the version |
| `log_dir` | Where Basalt's output is written (`<basalt_dir>/logs` if empty) |
| `options` | The launch settings shown in the UI: `key`, `label`, `flag`, `value` (empty = Basalt's default, nothing is passed), `choices` (each may carry its own `args`), `widget` (`slider`, `range`, `number`, `file`, `save`), `limit`, `fixed_limit` (false: the context limit follows the model), `help`, `group`, `default_hint`. An option of your own is shown in the main window |
| `extra_args` | Fixed arguments appended to every launch |
| `status_fields` | Data shown from `/v1/status`: `label`, dotted `path`, optional `total_path`, `format` |
| `autotest` | What the test combines (`vary`), what it then tries one by one on the winner (`then`) and the tie margin (`tie_percent`) |
| `auto` | The current recommendation, including `basalt_version` when the test detected a release (written by the app) |
| `test_history` | Previous test recommendations by model file name, one per other Basalt release, plus the first unversioned result if present (written by the app) |
| `test_skips` | Basalt versions that need no further offer for each model, including skipped tests, setup and the initial release for existing models |
| `memory` | What real starts taught the memory estimate, per model (written by the app) |
| `models_dir` | Folder for the downloaded models (empty = that of the current model) |
| `models` | Settings of the models used before, which come back with them (written by the app) |
| `context_shared`, `context_wanted` | The same context with every model, and which one, instead of the one each had |
| `setup` | Folder chosen in the first installation, and the model it was getting if it did not finish (written by the app) |
| `ui` | `language` (`auto`/`es`/`en`), `backdrop` (`acrylic`/`mica`/`none`), `close_action` (`tray`/`stop`/`leave`), `check_updates`, `theme` (`dark`/`light`/`auto`), `color_blind`, `chat_history` (keep the chats), `git_branch` (first branch of new repositories; empty: the one git has set), `simple` (the main window without the launch settings), `chat_instructions`, `chat_effort` (last level of thinking), … |

## Command line

```
Magma.exe                     opens the window
Magma.exe start               starts Basalt and waits until the model is loaded
Magma.exe stop                unloads the model and stops Basalt
Magma.exe status              checks whether the configured Basalt is responding
Magma.exe args                dry run: what is detected and the command line that would be used
Magma.exe test                runs the performance test and saves its recommendation for the automatic settings
Magma.exe versions            lists the versions of Basalt: installed (* in use) and published
Magma.exe install [X.Y.Z]     installs that version of Basalt, or the latest one, beside the others
Magma.exe use X.Y.Z           changes to a version that is installed
Magma.exe --settings [tab]    opens the window on Settings (basalt | chat | app | install)
Magma.exe --chat              opens the chat as soon as Basalt is running
Magma.exe --results           shows the matching test or the latest results for this model
Magma.exe --models            opens the window with the models to download
Magma.exe --setup             opens the window of the first installation
Magma.exe --versions          opens the window with the versions of Magma and Basalt
```

**Compatibility change for scripts.** `status` now exits with **4** when a server answers but Magma
cannot verify that it belongs to the configured installation. It omits the reported model and context
in that case. Exit **3** means no response. Exit **0** means a verified server answered, even if the
model is still loading or its state is unknown.

An open chat keeps your draft while the server is unverified or its model state is unknown.
Sending, retrying and asking for a summary wait for verification and a known state. Imports use
the saved token count or a local estimate in the meantime. An API key warning from the model list
still lets you send a message. A successful reply clears the warning for that server and key.

Diagnostics: set the environment variable `MAGMA_DEBUG` to log every mouse click the window receives to
`%TEMP%\magma-debug.log`.

## Updates and network use

The app talks to the local Basalt server and, to look for updates, to GitHub: it reads the latest release of this
repository and of Basalt's at startup (unless turned off) and downloads nothing until you click. The windows of models
and of the first installation ask Hugging Face for the list when you open them. Installing a version of Basalt downloads from GitHub and PyPI. The new executable is accepted only if
its SHA-256 matches the one GitHub publishes and it starts; then it takes the place of the old one, which is deleted on
the next start.

## Building

Requires Rust (stable) with the MSVC toolchain on Windows: Visual Studio Build Tools with the C++ workload (for the
linker, the Windows SDK and `rc.exe`, which embeds the icon).

```
cargo test
cargo build --release    # target/release/Magma.exe
```

On Linux the same commands need a C compiler (`gcc`), for the cryptography of HTTPS. Because of it the Linux side cannot be checked
from Windows with `--target`: WSL does. [packaging/appimage.sh](packaging/appimage.sh) makes the AppImage; build the program on an
old distribution (Debian 12), as it only runs with the C library it was built with or a later one.

## Project layout

```
src/
  main.rs         entry point: window or command-line mode
  cli.rs          start | stop | status | args | test | versions | install | use
  config.rs       magma.json: paths, options as data, status fields
  probe.rs        version, accepted flags (--help), pre-start check
  setup.rs        first installation: what the computer needs, model to propose, first settings
  versions.rs     versions of Basalt: releases, installing, shared Python and CUDA, changing and deleting
  catalog.rs      models on Hugging Face: list, fit, download
  family.rs       what each model accepts
  download.rs     HTTPS downloads: resumable, verified with SHA-256
  updater.rs      updates of the app from its GitHub releases
  github.rs       what both have in common: reading a release and the hash of its file
  api.rs          tolerant HTTP client (/health, /v1/models, /v1/status, unload, chat speed)
  chat.rs         the chat's requests to Basalt, read as they arrive
  markdown.rs     a reply as blocks (math.rs: formulas as symbols)
  attach.rs       files that go with a message
  folder.rs       the folders of a chat: the tools of the model and what keeps them safe
  workspace.rs    the list of workspaces (workspaces.json, beside the settings)
  git.rs          branch, changes, commit and switch, through the git program
  history.rs      the saved chats
  export.rs       a chat as a web page or Markdown, and back
  launcher.rs     build the command line, start, stop safely, logs
  controller.rs   background thread: polling, start/stop/test commands, state snapshot
  memory.rs       VRAM/RAM estimate from the model file header, corrected with Basalt's own log
  recommend.rs    hardware-based recommendation, for the automatic settings
  autotest.rs     the performance test
  i18n.rs         English and Spanish texts
  ui/             egui window (app.rs), settings (settings.rs), models (models.rs), versions and updates (versions.rs), first installation (setup.rs), test results (results.rs), chat (chat.rs, markdown.rs, tree.rs, changes.rs), theme and fonts (mod.rs), tray (tray.rs and its folder), what Wayland needs apart (desktop.rs)
  platform/       OS-specific code behind the same functions (windows.rs, linux.rs, wayland.rs)
  wheel.rs        opens the CUDA packages on Linux
packaging/        the AppImage
tests/fixtures/   real Basalt help output and /v1/status samples used by the unit tests
```

### Publishing a release

Set the version in `Cargo.toml`, commit, and push a tag with the same version (`v0.2.0`). The
[release workflow](.github/workflows/release.yml) tests, builds and uploads the executable and the portable zip for Windows and the AppImage for Linux to a draft
release; the apps already installed see it once the draft is published.

## License

[GPL-3.0](LICENSE) (that version only), © 2026 [Alejandro Gil Segura](https://github.com/AGS26). The versions up to 0.7.0 were published under the MIT license, and keep it. Basalt's name and honeycomb icon belong to the Basalt project (MIT, © 2026 Jesús Gulfo);
see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). This project is not affiliated with Basalt.
