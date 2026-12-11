# Defer two-process architecture until GPUI supports fast cold starts

## Status

Proposed / Deferred (staying on single-process `master` for now)

## Context

In the single-process release build on Linux, `altumflow serve` starts around 34–40 MiB RSS before any window opens, then stays at ~120–132 MiB RSS on Intel Iris Plus (Mesa) and 200+ MiB RSS on 24 GiB / NVIDIA hosts after opening and closing the translation popup and Settings window.

Live `/proc/<pid>/smaps` profiling of the `master` release binary (`69.4 MiB`, Intel CoffeeLake Iris Plus 655, Hyprland) across 10 popup open/close cycles showed:

- **No unbounded leak**: RSS rises from `34.1 MiB` (initial idle after font scan) → `109.8 MiB` (after cycle 1) → `131.6 MiB` (after cycle 3), then stays completely flat through cycle 10 (`131.6 MiB`).
- **Breakdown after closing all UI windows (`~122.6–131.6 MiB` RSS)**:
  - `Anon/Heap` (`[heap]` + `[anon]`): `52.2–62.0 MiB` (`MALLOC_ARENA_MAX=2` reduces this by only `~1 MiB`, so it is not mainly multi-arena fragmentation; it reflects retained GPUI/`wgpu`/Mesa allocations and untrimmed glibc heap).
  - `Binary` (`/target/release/altumflow`): `31.4–33.7 MiB` (`Cargo.toml` has no `[profile.release]` LTO/strip tuning and embeds `gpui::assets::AllAssets`).
  - `GPU/Vulkan/Mesa`: `29.6 MiB` — **`23.8 MiB` of which is unused OpenGL/Gallium/LLVM** (`libLLVM.so.23.1` `15.3 MiB`, `libgallium` `8.2 MiB`, `libEGL_mesa.so` `0.3 MiB`), pulled in solely because `gpui-pre-wgpu` (`WgpuContext::instance`) hardcodes `wgpu::Backends::VULKAN | wgpu::Backends::GL` and ignores `WGPU_BACKEND=vulkan`. The actual Intel Vulkan driver (`libvulkan_intel.so` + `libvulkan.so`) is only `5.3 MiB`.
  - `OtherLibs` (`libc`, `libstdc++`, `libm`, `libicuuc`, `libxkbcommon`, etc.): `8.1 MiB` (`2.4 MiB` PSS).
  - `Fonts`: `1.4 MiB`.
- On NVIDIA hosts, `libGLX_nvidia.so`, `libnvidia-glcore.so` (`35 MiB`), and `libnvidia-gpucomp.so` (`69 MiB`) additionally carry `DF_STATIC_TLS`, so glibc marks them non-unloadable (`NODELETE`) until process exit.

## Evaluated Two-Process Architecture

A full two-process prototype was built and verified on the `two_process_version` worktree:

1. **`altumflow` lightweight resident daemon (`crates/daemon`)** — zero GPUI, Vulkan, fontconfig, or SQLite dependencies (`3.6 MiB` stripped release binary, **`4.87–6 MiB` RSS**). Owns single-instance locking and activation socket, Global Shortcuts portal (`ashpd`), tray icon (`ksni`), persistent Wayland primary selection (`ext_data_control` / `zwlr_data_control`), `PopupSession` state (popup dimensions and language pair), KWin script cleanup on quit, and on-demand `altumflow-ui` lifecycle management.
2. **`altumflow-ui` on-demand GPUI worker** — launched over a per-worker Unix domain socket using NDJSON messages (`altumflow-ipc`: `Init`, `Translate`, `OpenSettings`, `Quit`, `Ready`, `SessionUpdated`, `IdleShutdownRequest`).
   - Preserves `PopupSession` across worker restarts by syncing changes back to the daemon.
   - Keeps the worker alive while any provider reports active background work (`ProviderSettings::has_background_work`, covering ECDICT/FreeDict downloads).
   - Uses a sequence-numbered `IdleShutdownRequest { last_seq }` ↔ `Quit` handshake so triggers arriving during idle exit are never dropped.
   - Decouples daemon session identity (`session_owner_pid`) from the UI worker window PID (`std::process::id()`) in Hyprland/KWin scripts so `last_position` persists across worker restarts.

### Prototype Findings

- **Memory**: Pure background RSS dropped to **~5–6 MiB**, and 100% of GPUI/GPU/driver memory is reclaimed once `altumflow-ui` exits.
- **Warm latency**: While `altumflow-ui` is still alive within its idle grace period (`ALTUMFLOW_UI_IDLE_SECS`), activation speed matches the single-process build.
- **Cold latency (blocker)**: After `altumflow-ui` exits, the next activation suffers a noticeable delay, violating the responsiveness expectation in [ADR 0003](0003-show-the-popup-before-cloud-translation-completes.md). Root causes verified in `gpui-pre-linux-0.3.16` and `gpui-pre-wgpu-0.3.16`:
  1. `LinuxCommon::new` hardcodes `CosmicTextSystem::new("IBM Plex Sans")` → `cosmic_text::FontSystem::new()` → `fontdb::Database::load_system_fonts()`, synchronously walking and parsing all system font files before GPUI even spawns its dispatcher threads (**> 1 second** on this host; no official GPUI API exists to disable or defer this).
  2. `WgpuContext::instance` hardcodes `wgpu::Backends::VULKAN | wgpu::Backends::GL`, forcing both Vulkan and EGL/Gallium/LLVM initialization on every cold start.
  3. Shader pipelines are recompiled from WGSL (`naga`) into the GPU driver without a persistent pipeline cache.

Maintaining out-of-tree patches to GPUI crates is explicitly out of scope.

## Decision

Keep the **single-process architecture** on `master` for now so translation popup activation remains consistently fast without cold-start stalls. Do not carry out-of-tree GPUI patches.

In the near term, pursue lossless single-process memory improvements on `master` (release profile LTO/strip, replacing `AllAssets` with `icon_assets!`, investigating `malloc_trim(0)` / alternative allocators) while accepting that single-process RSS has a GPU-dependent floor (~80–95 MiB on Mesa while `Backends::GL` loads `libLLVM`/`libgallium`, and higher on NVIDIA due to `STATIC_TLS`).

## When to Revisit Two-Process Refactoring (GPUI Readiness Criteria)

Reconsider reviving the two-process architecture only when upstream GPUI (via official public APIs in `gpui-kit` / `gpui-linux` / `gpui-wgpu`, without local patches) reaches **all three** of the following milestones:

1. **Lazy or fontconfig-cached system font loading**: `gpui-linux` exposes an official configuration (or default behavior) that resolves fonts on demand via `fontconfig` caches instead of synchronously scanning all `/usr/share/fonts` files in `LinuxCommon::new`, reducing text-system startup from > 1 s to tens of milliseconds.
2. **Configurable graphics backend selection**: `gpui-wgpu` exposes an official API (or respects `WGPU_BACKEND`) to restrict initialization to `wgpu::Backends::VULKAN` (avoiding `libEGL_mesa` / `libgallium` / `libLLVM` loading on Mesa), or provides a lightweight CPU/software rendering path suitable for short-lived popup windows.
3. **Fast cold-start GPU initialization**: `gpui-wgpu` supports persistent `wgpu::PipelineCache` (or equivalent fast pipeline startup) so a cold `altumflow-ui` launch from daemon trigger to first frame consistently meets or approaches [ADR 0003](0003-show-the-popup-before-cloud-translation-completes.md)'s ≤ 150 ms P95 target.

### Additional Two-Process Optimizations to Include When Revived

When the GPUI criteria above are met and the two-process refactor is restarted:

- Run `desktop::prepare_popup` (`hyprctl eval`) in the daemon **in parallel** with `altumflow-ui` startup (using `child.id()` immediately after `spawn()`) to remove compositor rule setup from the critical path.
- Replace the `10 ms` polling sleep in worker socket accept with blocking `poll` + `SIGCHLD`/pipe readiness.
- Replace `gpui::assets::AllAssets` with `gpui::assets::icon_assets!` to shrink the `altumflow-ui` ELF and page-in cost.
- Tune `ALTUMFLOW_UI_IDLE_SECS` (e.g., 3–5 minutes default) so active translation sessions remain warm while long idle periods drop back to ~5–6 MiB.

*(Note: If upstream GPUI also adds clean single-process idle reclamation alongside Milestone 2, single-process idle RSS on non-`STATIC_TLS` GPUs may drop below 60–70 MiB on its own, making the two-process split unnecessary on those systems.)*
