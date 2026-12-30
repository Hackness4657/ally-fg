<h1 align="center"><img src="assets/icon.png" width="48" align="absmiddle" alt=""> &nbsp;Ally FrameGen</h1>

<p align="center">
  <strong>More FPS. Same power budget. Ready for 120–165 Hz Spatial 3D.</strong><br>
  NPU-powered frame generation optimized for <strong>AMD Ryzen AI Max+ 395 ("Strix Halo")</strong> handhelds (GPD Win 5, OneXFly Apex, AYANEO NEXT II), ROG Xbox Ally X, and Windows 11 devices with AMD XDNA 2.
</p>

<p align="center">
  <a href="assets/menu-fh6.png"><img src="assets/ally-x.png" width="620" alt="ROG Xbox Ally X running Forza Horizon 6 with the Ally FrameGen overlay. View the menu up close."></a>
</p>

<p align="center">
  <a href="#install"><strong>Install</strong></a> &nbsp;·&nbsp;
  <a href="#live-3d-120165-hz-capture-live-3d-npu-v201"><strong>Live 3D (120–165 Hz)</strong></a> &nbsp;·&nbsp;
  <a href="#ryzen-ai-max-395-strix-halo-optimizations"><strong>Max+ 395 Handhelds</strong></a> &nbsp;·&nbsp;
  <a href="#controls">Controls</a> &nbsp;·&nbsp;
  <a href="#which-mode-should-i-use">Modes</a> &nbsp;·&nbsp;
  <a href="#performance-at-13-w">Benchmarks</a> &nbsp;·&nbsp;
  <a href="#common-questions">FAQ</a>
</p>

- **More GPU headroom for your game.** The 50 TOPS XDNA 2 NPU handles AI motion estimation to keep Radeon 8060S / 890M GPU overhead at ~0.18 ms.
- **Capturable by Live 3D engines at 120–165 Hz (`3DCAP : ON`).** Uses zero-copy D3D11 per-window `Windows.Graphics.Capture` so the interpolated 120–165 Hz overlay (`WDA_NONE`) can be captured directly by [**Live 3D NPU v2.0.1+**](https://github.com/Hackness4657/live3d-npu/releases/tag/v2.0.1) without mirror feedback loops.
- **Tuned for AMD Ryzen AI Max+ 395 ("Strix Halo") handhelds.** Dual-CCD L3 cache thread pinning (isolating NPU glue onto CCD1 while leaving CCD0 free for your game), dynamic **120 / 144 / 165 Hz+** refresh pacing, Hi-DPI HUD scaling for 1200p / 2400×1504 / 4K screens, and automatic detection of GPD / OneXPlayer / AYANEO companion overlays.
- **No DLL swaps or injection.** Ally FrameGen runs as a separate overlay and leaves your game files untouched.

## What you need

- **Windows 11** and an **AMD XDNA 2 NPU** — supports **Ryzen AI Max+ 395 / Max+ 388 / Max 385** (GPD Win 5, OneXFly Apex, AYANEO NEXT II, ROG Flow Z13), **Ryzen AI Z2 Extreme** (ROG Xbox Ally X), and **Ryzen AI 300** series.
- The AMD NPU driver (`32.0.203.280` or newer) and either the Windows ML AMD NPU Execution Provider (`Microsoft.WinML.AMD.NPU.EP.Framework`) or AMD Ryzen AI Software (`1.7`–`1.9`).
- A game in **Borderless Windowed** or **Windowed** mode.

## Install

Ally FrameGen is portable. No installer is needed.

1. Download the Windows x64 package from [Releases](https://github.com/Hackness4657/ally-fg/releases) (or build `ally_fg.exe` via GitHub Actions and place it alongside the [XDNA 2 Runtime Pack v2](https://github.com/sdil87/ally-fg/releases/tag/runtime-v2)).
2. Extract the ZIP into its own folder, such as `Documents\Ally FrameGen`. Make sure `ally_fg.exe` is next to `onnxruntime.dll` and the three `v4_*_ctx.onnx` files.
3. Open your game. Double-click `ally_fg.exe`, then switch back to the game.

**Frame generation and Live 3D Capture Mode (`3DCAP : ON`) are already on.** Look for the FPS counter in the top-left corner once your game window is focused.

In a game, try a slow camera turn. At **55–60 captured FPS**, **2X** / **3X** targets **120 FPS** on 120 Hz panels (GPD Win 5, OneXFly Apex, XREAL Aura) and up to **165 FPS** on 165 Hz panels (AYANEO NEXT II). Press **Alt + Page Up** to turn frame generation off, then again to compare.

## Live 3D 120–165 Hz Capture ([Live 3D NPU v2.0.1+](https://github.com/Hackness4657/live3d-npu/releases/tag/v2.0.1))

Upstream Ally FrameGen marks its overlay `WDA_EXCLUDEFROMCAPTURE` because it captures the entire monitor via DXGI Desktop Duplication—making generated frames invisible to downstream 3D engines.

This fork defaults to **Live 3D Capture Mode (`3DCAP : ON`)**:
1. **Zero-feedback per-window WGC game capture:** Ally FrameGen captures the active game `HWND` directly from DWM via zero-copy D3D11 `Windows.Graphics.Capture`, so its own 120–165 Hz overlay uses `WDA_NONE` and is **100% visible** to Live 3D NPU (`wgc_monitor`, `dxgi`, or `wgc_window`).
2. **Recommended capture mode in Live 3D NPU:**
   - Use **`wgc_monitor` ("全桌面空間 3D Spatial Desktop" — default)**, **`dxgi`**, or **`wgc_window` → `"Ally FrameGen..."`** so Live 3D NPU ingests the full 120–165 Hz interpolated stream. *(Avoid `wgc_active`, which captures the raw underlying game `HWND` directly.)*
3. **Automatic Live 3D NPU coordination:** When you press **`Alt + G`** in Live 3D NPU:
   - Ally FrameGen automatically hides its top-left 2D FPS/graph box while its menu is closed so Depth Anything V2 + MPI Stereo synthesize clean, HUD-artifact-free 3D frames.
   - On single-screen 3D displays (e.g. ZONDISION ZIMO M1 or handheld panels in click-through mode), Ally FrameGen automatically slots its topmost Z-order right below `Live3DAuraNPU_*` so 2D and 3D layers never fight.
   - **Cooperative XDNA 2 NPU sharing:** Both Ally FrameGen (`X2` DualPyr v4-Fast) and Live 3D NPU (`VAIML` Depth + MPI Stereo) share the 50 TOPS XDNA 2 NPU cleanly without false 350 ms window-hide drops.

## Ryzen AI Max+ 395 ("Strix Halo") Optimizations

- **Dual-CCD L3 cache affinity:** Automatically detects multi-CCD processors (`GetLogicalProcessorInformationEx`) and pins the NPU worker + 4-thread L1/L3 feature-warping pool to the secondary CCD (**CCD1**), leaving all 8 Zen 5 cores and 32 MB L3 on **CCD0** dedicated to the game (overrideable via `ALLY_FG_CPU_AFFINITY`).
- **120 Hz / 144 Hz / 165 Hz+ dynamic pacing:** Queries your active panel's refresh rate automatically (`EnumDisplaySettingsW`), expands the capture ring to 32 frames for high Radeon 8060S base frame rates, and adds **`A144`** and **`A165`** adaptive targets.
- **Hi-DPI HUD & multi-adapter DXGI:** Scales the overlay menu cleanly across 1080p, 1920×1200 (16:10), 2400×1504 (3:2), and 4K screens, and selects the hardware GPU (`Radeon 8060S` or active USB4 eGPU) driving your display.
- **Hardened VitisAI EP 2.x & Ryzen AI 1.7–1.9 loader:** Includes the `Runtime.disable_residency_controller=false` crash guard, transitive DLL search-path setup (`WinError 1114` fix), semantic WindowsApps version sorting, and local `C:\Program Files\RyzenAI` SDK discovery.
- **Handheld companion ignore list:** Ignores **GPD Motion Assistant**, **OneXConsole**, **AYASpace**, **Handheld Companion**, **Live 3D NPU**, and **ASUS Armoury Crate** so mid-game TDP/3D overlays never steal game focus or overwrite per-game profiles.

## Uninstall

1. If you enabled **BOOT**, turn it off in the app menu. You can also right-click the tray icon and uncheck **Start at Windows Boot**.
2. Right-click the tray icon and choose **Quit Ally FrameGen**, or press **Ctrl + Alt + Q**.
3. To keep your settings, copy `ally_fg.cfg` and `ally_fg_profiles.ini` somewhere else.
4. Delete the folder you created during installation.

## Controls

![Hold View and press Menu to open settings. Hold View and click the right stick to toggle frame generation. Keyboard shortcuts are Alt + Page Down and Alt + Page Up.](assets/controller-shortcuts.svg)

**View** is the button with two overlapping rectangles, sometimes called **Select** or **Back**. **Menu** has three horizontal lines. Hold View and tap Menu to open settings.

| D-pad ↑ ↓ | D-pad ← → or A | B |
|:---:|:---:|:---:|
| Select a row | Change the setting | Close the menu |

<details>
<summary><strong>All shortcuts, tray controls, and CLI flags</strong></summary>

| Action | Controller | Keyboard |
|---|---|---|
| Turn frame generation on or off | View + press the right stick | Alt + Page Up (`Ctrl + Alt + S`) |
| Open or close the menu | View + Menu | Alt + Page Down (`Ctrl + Alt + M`) |
| Switch to 2X, 3X, or 4X | View + D-pad Down (2X) or Up (3X) | Ctrl + Alt + 2, 3, or 4 |
| Toggle Live 3D Capture Mode (`3DCAP`) | Choose **3DCAP** in the menu | Ctrl + Alt + L |
| Compare both views side by side | Choose **SPLIT** in the menu | Ctrl + Alt + C |
| Quit the app | — | Ctrl + Alt + Q |

Optional CLI flags:
- `--max-fps <Hz>` — Override the maximum output frame rate ceiling (e.g. `--max-fps 165`).
- `--capture wgc` / `--capture dxgi` — Start in Live 3D Capturable WGC window mode (default) or legacy DXGI monitor mode.
- `--start-hidden` — Start minimized in the system tray with frame generation paused.

Right-click the icon in the Windows system tray to check the installed version, toggle frame generation, toggle Live 3D Capture Mode, open the menu, open GitHub Releases to check for updates, or quit.

</details>

**Handheld rear-button tip** — Map two back paddles (e.g. GPD WinControl, OneXConsole, AYASpace, or Armoury Crate SE) to **Alt + Page Up** and **Alt + Page Down** for single-button FG and menu toggles *(all shortcuts avoid `Alt + G/P/Z/A/T/W/S/C/D/H/R` so they never collide with Live 3D NPU)*.

## FPS and frame times

<p align="center">
  <img src="assets/fps-fh6.png" width="588" alt="Example overlay showing 40 captured FPS, 80 output FPS and a green frame-time graph with a yellow bump and a red spike.">
</p>

| In this example | What it means |
|---|---|
| **40** in white | The app captures 40 frames per second. |
| **80** in green | The app outputs 80 frames per second, including generated frames. |
| **Graph** | Each bar shows the time between output frames. A taller bar means a longer wait. Green is near or below the target, yellow is slower, and red marks a spike. |

You can hide the counter and graph separately with **FPS** and **GRAPH** in the menu (and when `3DCAP : ON` detects an active Live 3D NPU session, they hide automatically while the menu is closed).

## Which mode should I use?

Start with **MODE** set to **2X** (or **3X** for 120–165 Hz 3D when your game renders at 45–55 FPS). For games, aim for at least **30–40 captured FPS**. Extra frames make camera movement and stereoscopic 3D panning dramatically smoother, while the game still processes input at its own pace.

| Mode | What it does |
|---|---|
| **2X · 3X · 4X** | Targets a multiple of the captured frame rate, up to your display's active refresh rate (120 Hz, 144 Hz, 165 Hz, up to 240 Hz). |
| **A60 · A72 · A90 · A120 · A144 · A165** | Locks onto a specific output rate (e.g. **A120** for 120 Hz XREAL Aura / GPD Win 5 / OneXFly Apex 3D, or **A165** for 165 Hz AYANEO NEXT II). |

The app remembers your mode, FPS counter and graph preferences for each game.

## Try it on YouTube

Ally FrameGen also works with YouTube in your browser. Try a video with a slow camera pan, like a drone shot over a city. Let the player controls fade away, then press **Alt + Page Up** to compare how smoothly the buildings move across the screen. No browser extension needed.

Start with **2X**. If the white counter reads **30**, the app aims for **60 FPS** on screen. Playback speed stays the same.

The white counter tracks screen updates, so it can differ from the video's own frame rate. A moving cursor or an animated page can change the reading.

## Performance at 13 W

On the **ROG Xbox Ally X** in 13 W Silent mode, Ally FrameGen 2X raised the displayed frame rate in *Death Stranding Director’s Cut* from **42.1 to 74.9 FPS at 1080p** and from **51.3 to 89.4 FPS at 900p**.

Across both resolutions, the game’s own frame rate dropped by an estimated **11–13%** with Ally FrameGen, **23–25%** with OptiScaler and **about 31%** with Lossless Scaling. We estimated the game’s frame rate by dividing the 2X output by two.

<p align="center">
  <a href="assets/visuals/01_benchmark_13w.png#gh-light-mode-only"><img src="assets/visuals/01_benchmark_13w.png" width="840" alt="2X output at 1080p and 900p, respectively. Ally FrameGen reached 74.9 and 89.4 FPS, OptiScaler reached 63.3 and 79.5 FPS, and Lossless Scaling reached 58.2 and 71.2 FPS."></a>
  <a href="assets/visuals/01_benchmark_13w-dark.png#gh-dark-mode-only"><img src="assets/visuals/01_benchmark_13w-dark.png" width="840" alt="2X output at 1080p and 900p, respectively. Ally FrameGen reached 74.9 and 89.4 FPS, OptiScaler reached 63.3 and 79.5 FPS, and Lossless Scaling reached 58.2 and 71.2 FPS."></a>
</p>

<sub>Ally FrameGen v0.4.3-rc.1 · FSR 3.1 Quality · 120 Hz VRR · 15-second PresentMon runs with the same camera rotation and save.</sub>

## How it works

When the GPU handles both the game and frame generation, it has less time to render each game frame. That matters most when you’re playing at low power.

Ally FrameGen uses the **AMD XDNA 2 NPU** to track how objects move between frames while the GPU keeps rendering the game. The GPU then uses that motion data to draw extra frames. It also checks for fine details that stay in place, like a crosshair, to help keep them steady.

<p align="center">
  <a href="assets/visuals/02_npu_offload_flow.png#gh-light-mode-only"><img src="assets/visuals/02_npu_offload_flow.png" width="840" alt="The GPU captures game frames and sends them to the NPU for motion estimation. The GPU uses that motion data to draw intermediate frames."></a>
  <a href="assets/visuals/02_npu_offload_flow-dark.png#gh-dark-mode-only"><img src="assets/visuals/02_npu_offload_flow-dark.png" width="840" alt="The GPU captures game frames and sends them to the NPU for motion estimation. The GPU uses that motion data to draw intermediate frames."></a>
</p>

## Common questions

**The FPS counter is high, but the controls feel slow. What helps?**

Check the first number on the counter. If it’s below 30, try lowering the game’s graphics settings or render resolution. Fast turns can also show visual artifacts when the game’s frame rate is low.

**I opened the app, but there’s no window.**

The app runs in the system tray. Look under the hidden icons near the Windows clock. If you see the icon but no overlay, check that the game is in windowed or borderless mode and that **FG** and **FPS** are on in the menu.

**The app reports an NPU startup error.**

Check that the runtime ZIP is extracted and the files below are in the same folder. If they’re present, check your AMD NPU driver and the Windows ML provider (`Microsoft.WinML.AMD.NPU.EP.Framework`).

```text
ally_fg.exe
onnxruntime.dll
v4_enc_ctx.onnx
v4_coarse_ctx.onnx
v4_ref4_ctx.onnx
```

**Can I use it in multiplayer games?**

Ally FrameGen captures the screen and draws an overlay without injecting code into the game. Check your game’s rules for third-party overlays before using it online.

**How do I start Ally FrameGen with Windows?**

Enable **BOOT** in the menu. The app starts in the tray with frame generation off.

**How do I update without losing my settings?**

Quit the app and replace the app and runtime files together. Keep `ally_fg.cfg` and `ally_fg_profiles.ini` in the same folder.

<details>
<summary><strong>Build from source</strong></summary>

On Windows, run the following command from the project folder with Rust and the MSVC build tools installed.

```powershell
cargo build --release --locked
```

Copy `target\release\ally_fg.exe` into the extracted runtime folder. The runtime files are distributed separately from the source code.

To start in the tray with frame generation off, run this from the runtime folder.

```powershell
.\ally_fg.exe --start-hidden
```

</details>

## License

[MIT](LICENSE) · [Third-party notices](THIRD_PARTY_NOTICES.md)

<sub>Preview images from <a href="https://rog.asus.com/us/gaming-handhelds/rog-ally/rog-xbox-ally-x-2025/gallery/">ASUS</a> and <a href="https://store.steampowered.com/app/2483190/Forza_Horizon_6/">Forza Horizon 6</a>. Overlay values are illustrative.</sub>
