# Projet Yasmani

A fork of **[Darner](https://codefloe.com/TrustNo1/Darner)** (TrustNo1 and its many contributors,
itself the continuation of VIctory-NVIDIA), the compatibility layer that runs the Xbox Series
build of an Xbox title on Windows with its graphics translated to Direct3D 12, tuned and measured
on an **NVIDIA GeForce RTX 5070 12 GB / Intel Core i7-12700KF / 32 GB RAM**.

> **No game files, code, keys or assets are included.** You need your own legally obtained dump
> of the title. Not affiliated with or endorsed by the title's developer or publisher, nor by
> NVIDIA. GPL-3.0, like Darner: see [LICENSE](LICENSE) and [CREDITS.md](CREDITS.md).

Everything Darner documents still applies: its full README (every `DARNER_*` setting, the F1
menu, building, troubleshooting) is in **[docs/README-darner.md](docs/README-darner.md)**.

## What this fork changes

| Change | What it does | Measured here |
|---|---|---|
| **Resizable BAR windows on 12 GB cards by default** (`DARNER_WINDOWS_BAR_MB=4096` from a 10 GiB card budget instead of 14) | The game's memory windows live in card memory the CPU writes over the bus, instead of PC memory the card reads over PCIe. Darner turned this on only for 16 GB cards or PCs with little RAM; an RTX 5070 reports about 10.3 GB. `DARNER_WINDOWS_BAR_MB=0` turns it off. | **34.2 → 31.7 ms a frame** (4 and 2 runs) |
| **Refreshes merged as lists are recorded** (`DARNER_MERGE_REFRESH`, on; `=0` turns it off) | The submitting thread looked through ~8,800 refresh steps a frame, ~7,800 of which copied nothing. Refreshes of one buffer copy are now merged into one step on the recording threads, while only refreshes and fills stand between them (the same span the submission's batch took anyway). | **31.3 → 30.2 ms a frame** (3 runs each, windows in card memory on) |
| **VI Launcher** ([tools/vi-launcher](tools/vi-launcher)) | A small Windows launcher (C#/WPF, built with the compiler that ships with Windows): pick the engine, launch, and an OPTIONS page for DLSS, frame generation, console profile, FPS cap, video memory limit, shader preload and clearing the shader cache. It reads the title's own art from your dump; it ships none. | — |
| **Bench script** ([tools/bench/measure.ps1](tools/bench/measure.ps1)) | Starts the game on a home of its own, walks into the prologue with scripted keys, samples the frame time every 5 s. | — |

Net, on this PC: **~34.2 → ~30.2 ms a frame, ~29 → ~33 frames a second rendered** (+12 %),
Series S profile, 1280x720, no DLSS, no frame generation, ray tracing off. With DLSS and frame
generation on (F1 or the launcher's OPTIONS), the frames shown are 2x to 4x that.

### How it was measured

- `tools/bench/measure.ps1`, release build, `DARNER_LOG=warn`, same scene (the opening rooms),
  the median of the window title's ms/frame between 100 and 245 s after start, runs of a change
  and of its baseline alternated. One run varies by ±1-2 ms, so each change was run 2-4 times.
- What the submitting thread spends a frame on is in the log at `DARNER_LOG=info`
  (`preparing per frame, the submitting thread: ...`).

### Where the time goes now (this PC, `DARNER_LOG=info`)

The submitting thread spends ~21 ms of a ~30 ms frame preparing submissions: asking the write
watch 3.4 ms, the lists' steps 7.8 ms (refreshes 3.0), copies in the card's memory 3.7 ms (of
which ~2.3 ms are ~10 waits a frame for what shaders wrote to come back), sending 1.4 ms, waiting
for the submission lock 2.8 ms. That is where the next work goes.

## Build and run

```powershell
cargo +1.98.1-x86_64-pc-windows-msvc build --release --locked -p darner
target\release\darner.exe play "D:\path\to\your\dump\game_scarlett_master.exe"
```

The pinned toolchain must be the MSVC one (`x86_64-pc-windows-msvc`); a GNU default toolchain
fails on `dlltool`. The first start builds every shader and stutters; F1 > TOOLS > PRELOAD
SHADERS (or the launcher's option) builds them ahead.

The launcher:

```powershell
powershell -ExecutionPolicy Bypass -File tools\vi-launcher\build.ps1
tools\vi-launcher\VILauncher.exe
```

## Credits

All of Darner's authors and the projects it credits ([CREDITS.md](CREDITS.md),
[docs/README-darner.md](docs/README-darner.md#credits)). The idea of putting the title's memory
in card memory the CPU maps comes from
[VIctory-SandBar](https://github.com/SandBar-developer/VIctory-SandBar), which credits
[lobomfz/VIctory-xmem](https://github.com/lobomfz/VIctory-xmem).
