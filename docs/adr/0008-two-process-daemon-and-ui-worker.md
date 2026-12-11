# Separate the resident daemon from the GPUI UI worker

## Context

In a single-process GPUI application on Linux, resident memory stays above 200 MiB after opening and closing the translation popup or Settings window, even when no windows are open:

- NVIDIA's Vulkan ICD libraries (`libGLX_nvidia.so`, `libnvidia-glcore.so`, `libnvidia-gpucomp.so`) carry `DF_STATIC_TLS`, so glibc marks them non-unloadable (`NODELETE`) for the lifetime of the process.
- `gpui-pre-linux` retains `WgpuContext` on `WaylandConnection` and `CosmicTextSystem` font caches in `LinuxCommon` across window closes.
- Eager GPUI startup scans all system fonts (`fontdb::Database::load_system_fonts`) and maps the full GPUI binary even before any window opens.

This breaks the idle memory goal in [ADR 0003](0003-show-the-popup-before-cloud-translation-completes.md) (≤ 100 MiB idle RSS) and prevents pure background memory from dropping back to a few megabytes.

## Decision

Split Altumflow into two processes built from one Cargo workspace:

1. **`altumflow` (lightweight resident daemon, `crates/daemon`)** — has no GPUI, Vulkan, fontconfig, or SQLite dependency. It owns the single-instance lock and activation socket, Global Shortcuts portal registration, StatusNotifierItem tray icon, persistent Wayland primary selection connection (`ext_data_control` / `zwlr_data_control`), session state (popup size and language pair), and KWin script cleanup on quit.
2. **`altumflow-ui` (on-demand GPUI UI worker, root crate)** — spawned by `altumflow` over a per-worker Unix domain socket (`altumflow-ipc`) when the user opens the translation popup or Settings. It renders all windows, runs translation backends and dictionary downloads, syncs session updates back to the daemon, and exits cleanly after an idle grace period (`ALTUMFLOW_UI_IDLE_SECS`, default `30`) once all windows are closed and no provider has active background work (such as ECDICT or FreeDict downloads).

To avoid dropping triggers during idle shutdown, the UI worker sends `IdleShutdownRequest { last_seq }` and only exits when the daemon confirms `last_seq == last_sent_seq` with `Quit`.

Compositor popup policies decouple the daemon session identity (`session_owner_pid`) from the UI worker window PID (`std::process::id()`) so Hyprland preserves `last_position` across UI worker restarts within the same daemon session.

## Consequences

- **Pure background RSS** drops to a lightweight daemon (~5–10 MiB) both before the first UI open and after the UI worker exits post-close, reclaiming 100% of GPUI, Vulkan/NVIDIA driver, and font memory.
- **Warm vs. cold latency (ADR 0003):** Consecutive translations within the idle grace period (`30s` default) reuse the warm `altumflow-ui` process and keep warm shortcut-to-first-frame latency under the 150 ms P95 goal. The first activation after the idle grace period incurs a cold start of `altumflow-ui` (GPUI + font scan + Vulkan init). Users can tune `ALTUMFLOW_UI_IDLE_SECS` (`0` for immediate exit on close, or a larger value to stay warm longer).
- **Packaging (ADR 0005):** The Arch Linux package ships both `altumflow` and `altumflow-ui` in the same directory (`/usr/bin/altumflow` and `/usr/bin/altumflow-ui`), and `altumflow` resolves `altumflow-ui` next to its own executable (with `ALTUMFLOW_UI_BIN` override).
