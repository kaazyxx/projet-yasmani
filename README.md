<h1 align="center">
  <br>
  <img src="branding/yasmani-logo.png" width="200" alt="Projet Yasmani logo">
  <br>
  <b>Projet Yasmani</b>
  <br>
</h1>

<h4 align="center">The Xbox Series build of an Xbox title on a Windows PC with an NVIDIA RTX card, from your own copy: Darner, tuned and measured on an RTX 5070 12 GB.</h4>

<p align="center">
  <a href="#where-it-stands">Where it stands</a> |
  <a href="#playing-it">Playing it</a> |
  <a href="#what-this-fork-changes">What this fork changes</a> |
  <a href="#known-problems">Known problems</a> |
  <a href="#how-it-fits-together">How it fits together</a> |
  <a href="#want-to-help">Want to help?</a> |
  <a href="#credits">Credits</a> |
  <a href="#license">License</a>
</p>

> [!IMPORTANT]
> **No game files, code, keys or assets are in this repository, and none ever will be.** You need
> your own legally obtained copy of the title's Xbox Series package. Nothing here decrypts or works
> around any protection. Not affiliated with or endorsed by the title's developer or publisher, by
> Microsoft or by NVIDIA. There are **no releases and no installers**: anyone offering you a
> "Yasmani.exe", a password-protected zip or a "playtest" download is not us.

Projet Yasmani is a fork of **[Darner](https://codefloe.com/TrustNo1/Darner)** (TrustNo1 and its
many contributors, the continuation of VIctory-NVIDIA). It keeps everything Darner does and adds
memory work measured on one NVIDIA RTX 12 GB PC. Darner's own README, with every setting, is in
[docs/README-darner.md](docs/README-darner.md): read `DARNER_` as `YASMANI_` and `darner.exe` as
`yasmani.exe`.

## Where it stands

| | |
|---|---|
| **PC** | Windows 11, Intel Core i7-12700KF, 32 GB RAM, **GeForce RTX 5070 12 GB**, resizable BAR on |
| **Settings** | Series S profile, 1280x720, no DLSS, no frame generation, ray tracing off |
| **Rendered frame rate** | **about 30.2 ms a frame, about 33 frames a second**, in the opening rooms |
| **Before this fork (Darner as it is)** | about 34.2 ms a frame, about 29 frames a second, same rooms |
| **With DLSS Quality and frame generation** | **53-55 fps shown** at 2x (27 rendered), **76 fps shown** at 3x (25 rendered) |
| **Crashes and device losses** | none in the measured runs (about 30 runs of 4 minutes each, 2026-12-03) |

How it was measured, on 2026-12-03: `tools/bench/measure.ps1`, release build, the median of the
window title's ms/frame between 100 and 245 s after start, each change run 2 to 4 times alternating
with its baseline (one run varies by ±1-2 ms). What the submitting thread spends a frame on is in
the log with `YASMANI_LOG=info` (`preparing per frame, the submitting thread: ...`).

## Playing it

You build the program on your own PC from this source; it then runs the title's own executable
from your dump.

### What you need

- **Your own copy**: the title's Xbox Series package, version 1.0.2.1, with its files readable on
  disk (the folder that holds `game_scarlett_master.exe`).
- **Windows 11 24H2 or newer, x64**, a CPU with AVX2, **32 GB of RAM** recommended.
- **An NVIDIA GeForce RTX card** with a recent driver; **resizable BAR on** in the BIOS for the
  memory work below (the program runs without it, slower).
- **Rust** through [rustup](https://rustup.rs) (the pinned 1.98.1 MSVC toolchain installs itself)
  and **Visual Studio 2022 Build Tools** with C++.

### Starting it

1. Clone this repository (or download its ZIP).
2. Build, with the MSVC toolchain (a GNU default toolchain fails on `dlltool`):
   ```powershell
   cargo +1.98.1-x86_64-pc-windows-msvc build --release --locked -p yasmani
   ```
3. Start it on your dump:
   ```powershell
   target\release\yasmani.exe play "D:\your\dump\game_scarlett_master.exe"
   ```
   The first start asks once to download NVIDIA's DLSS files (from NVIDIA's own GitHub) and builds
   every shader: it stutters until they are built. **F1 > TOOLS > PRELOAD SHADERS** builds them ahead.
4. In the game: **F1** settings, **F3** stats panel, **F2** says whether the CPU or the card limits.

Or use the **VI Launcher** ([tools/vi-launcher](tools/vi-launcher)): build it with
`powershell -ExecutionPolicy Bypass -File tools\vi-launcher\build.ps1`, pick the engine, LAUNCH.

| Switch | Does |
|---|---|
| `YASMANI_WINDOWS_BAR_MB` | Memory windows in card memory the CPU writes over the bus. 4096 by default from a 10 GiB card budget (12 GB cards); `0` turns it off. |
| `YASMANI_MERGE_REFRESH` | Refreshes of one buffer copy merged as lists are recorded. On; `0` turns it off. |
| `YASMANI_MENU_DLSS`, `YASMANI_MENU_FRAMEGEN`, `YASMANI_MENU_FPS` | What F1 (or the launcher) saves for DLSS, frame generation and the FPS cap. |
| `YASMANI_VRAM_BUDGET_MB` | The most video memory the game aims to use; lower it if other programs are open. |
| `YASMANI_LOG` | `info` writes the per-frame cost lines used for every number here. |

Settings go in `%LOCALAPPDATA%\yasmani\yasmani-settings.txt` (one `NAME=value` a line) or on the
command line with `--set NAME=value`.

## What this fork changes

| Change | Why | Measured here |
|---|---|---|
| **Memory windows in card memory on 12 GB cards** (`YASMANI_WINDOWS_BAR_MB=4096` from a 10 GiB card budget instead of 14) | The game's memory windows live in card memory the CPU writes through resizable BAR, instead of PC memory the card reads over PCIe. Darner did this only for 16 GB cards or PCs with little RAM; an RTX 5070 reports about 10.3 GB. | **34.2 → 31.7 ms** a frame (4 and 2 runs) |
| **Refreshes merged as lists are recorded** (`YASMANI_MERGE_REFRESH`) | The submitting thread looked through about 8,800 refresh steps a frame, about 7,800 of which copied nothing. Refreshes of one copy are merged on the recording threads while only refreshes and fills stand between them: the same span the submission took anyway. | **31.3 → 30.2 ms** a frame (3 runs each) |
| **VI Launcher** | A small Windows launcher with an OPTIONS page: DLSS, frame generation, console profile, FPS cap, video memory limit, shader preload, clearing the shader cache. It reads the title's own art from your dump and ships none. | — |
| **Bench script** (`tools/bench/measure.ps1`) | Starts the game on a home of its own, walks into the opening rooms with scripted keys, samples the frame time every 5 s. | — |
| **Windows' table read-locked, new windows made outside the lock** (from VIctory-SandBar d0132b24) | Recording threads no longer queue behind each other on a write lock to look up an existing window. | no change standing or turning on this 12-core CPU (SandBar: waits 66.5 -> 5 ms on an RTX 3080 PC) |
| **`YASMANI_DYNAMIC_CHUNK=<slots>`** (off; from VIctory-SandBar) | Each recording thread takes dynamic descriptor slots 256 at a time instead of locking the heap for every table. | no change here (31.2 vs 31.0 ms standing, same spikes turning); left off |
| **`YASMANI_SLEEP0=spin:<n>|yield`** (off; new) | The title's `Sleep(0)` (about 13 a frame on the thread that paces each frame, 0.16 ms each) spins in place or yields only on its own core instead of Windows' `Sleep(0)`. | no change (29.8-32.2 ms either way): those waits are for the title's other threads' work |
| **Name and logo** | Darner renamed to Yasmani everywhere (`yasmani.exe`, `YASMANI_*`, `%LOCALAPPDATA%\yasmani`); an original logo. | — |

## Known problems

- **The limit is the CPU side, not the pixels.** On this PC the LOW preset (960x540, DLSS Performance)
  measured 30.7 and 31.2 ms a frame against ~31 ms at 1280x720 without DLSS (2026-12-03): the card is
  busy ~21.5 of ~26 ms in a timeline, mostly in passes whose cost does not scale with the size, and the
  game's own threads run ~25 ms a frame. DLSS mainly buys picture quality here; **frame generation buys
  frames shown**: DLSS Quality with 2x showed **53-55 fps** (27 rendered), with 3x **76 fps** (25 rendered).
- **One device hang in about 40 bench runs** (~2.7 hours, 2026-12-03; `0x887A0006`, no page fault):
  about 0.4 an hour, against 0.52 an hour PortWatch reports for Darner.

- **The submitting thread is still the limit** on this PC: about 21 ms of a 30 ms frame go to
  preparing submissions (asking the write watch 3.4 ms, the lists' steps 7.8 ms, copies in the
  card's memory 3.7 ms with about 10 waits a frame for what shaders wrote, the submission lock
  2.8 ms). That is where the next work goes.
- **Measured on one PC.** Other cards, especially 8 GB ones, may need `YASMANI_WINDOWS_BAR_MB=0`;
  please report your card, its memory and your frame rate.
- **The first run of every build stutters** while shaders build; preload them (F1 > TOOLS).
- **Ray tracing stays off**: on, it is slow and the picture breaks, as in Darner.
- Everything Darner lists under *What is known to be wrong* applies here too.

## How it fits together

| Piece | What it does | Where |
|---|---|---|
| `yasmani.exe` | Loads the title's own executable and runs it, with its system calls answered on Windows | `apps/yasmani` |
| Graphics translation | The title's command lists and GPU programs turned into Direct3D 12 | `crates/yasmani-gpu`, `crates/yasmani-shader` |
| System calls | The console's libraries the title calls, reimplemented | `crates/yasmani-hle` |
| VI Launcher | Starting and options, for players | `tools/vi-launcher` |
| Bench | The measurements in this README | `tools/bench` |

## Want to help?

- **Report your PC and frame rate**: card, its memory, CPU, RAM, the profile, and the ms/frame of the
  window title in the opening rooms, in an issue.
- **Measure before you change**: run `tools/bench/measure.ps1` with and without your change, two or
  three times each, and give both numbers.
- **Keep the rule**: no game files, keys or assets, ever.

## Credits

- **[Darner](https://codefloe.com/TrustNo1/Darner)**, TrustNo1 and all its contributors
  ([CREDITS.md](CREDITS.md)), and every project Darner credits
  ([docs/README-darner.md](docs/README-darner.md#credits)): the code this fork is built on.
- **[VIctory](https://github.com/Marvisak/VIctory)** (Marvisak), where this line of work started.
- **[VIctory-SandBar](https://github.com/SandBar-developer/VIctory-SandBar)**, for the idea of placing
  the title's memory in card memory the CPU maps, and
  **[lobomfz/VIctory-xmem](https://github.com/lobomfz/VIctory-xmem)**, which inspired it.
- **[Leonida Continued](https://github.com/ProjectLeonida/mandy)**, whose README this one's layout follows.
- The logo is original, made for this project; it uses no game or publisher artwork.

## License

GPL-3.0-or-later, like Darner: see [LICENSE](LICENSE).
