# LayerBench

**LayerBench** is a standalone, 64-bit interactive 3D conformance and edge-case stress workload written in pure Rust (`std` + direct Win64 APIs, zero external crate dependencies).

It is designed to run both **natively on Windows** and **inside 64-bit Windows compatibility layers** (such as `AnotherLayer`, Wine, or Proton) to verify loader behavior, thread synchronization, vectored exceptions, overlapped async file I/O, Direct3D 12 / DXGI COM execution, 3D PBR rendering with image-similarity checking, 48 kHz spatial audio, input/networking, and frame pacing.

## Quick Start

### 1. Autonomous 8-Suite Gauntlet (`--auto`)

Runs all 8 test suites unattended, writes a structured JSON report, renders a 1280×720 3D test frame via Direct3D 12, verifies it against a deterministic reference (`SSIM >= 0.990`), and prints a Pass/Fail table:

```powershell
.\LayerBench.exe --auto --out reports\layerbench-report.json --screenshot reports\layerbench_frame.png
```

If `assets\layerbench_scene.pak` is not yet present next to the executable or working directory, LayerBench automatically generates it on startup.

### 2. Interactive Live 3D Window (`--interactive`)

Opens a resizable Win32 window displaying the real-time 3D architectural scene with live FPS and VRAM stats in the window title bar:

```powershell
.\LayerBench.exe --interactive
```

**Interactive Controls:**
- `W` / `A` / `S` / `D` or Arrow Keys — Orbit & zoom camera
- `Left Thumbstick` / `Triggers` (XInput) — Controller camera orbit & zoom
- `Space` — Pause / resume scene rotation
- `R` — Run an on-demand edge-case burst (synchronization, guard-page check, audio DSP, VRAM query)
- `Esc` — Exit

## Running Inside a Compatibility Layer

Because `LayerBench.exe` is a single, self-contained 64-bit Windows executable with zero external DLL/crate dependencies beyond standard Windows system DLLs (`kernel32`, `user32`, `gdi32`, `ole32`, `bcrypt`, `ws2_32`, plus dynamic `d3d12`, `dxgi`, `d3dcompiler_47`, `xinput1_4`), you can launch it directly through your compatibility layer:

```bash
# Example inside a Windows compatibility layer (e.g. AnotherLayer)
al-run LayerBench.exe --auto --out reports/layerbench-report.json --screenshot reports/layerbench_frame.png
```

Compare the resulting `layerbench-report.json` and `layerbench_frame.png` against a native Windows run to spot subtle loader, sync, exception, VFS, D3D12, audio, or frame-pacing differences.

## What the 8 Test Suites Check

| Suite ID | Focus Area | What It Verifies |
| :--- | :--- | :--- |
| `01_pe64_loader_tls` | PE64 Loader & Entropy | Live ASLR image base, `.pdata` stack unwind lookup (`RtlLookupFunctionEntry`), static + dynamic `TlsAlloc` / `FlsAlloc` thread lifecycle & destructor callbacks, `LoadLibraryW` / `GetProcAddress`, and `BCryptGenRandom` OS entropy. |
| `02_cpu_threads_sync` | CPU Threads & Sync | Live core scaling (`GetSystemInfo`), high-contention `SRWLock` + `ConditionVariable` ring buffer, `WaitOnAddress` / `WakeByAddressAll` handoffs, and `CreateWaitableTimerExW` waits (`0` lost wakeups, `0` deadlocks). |
| `03_exceptions_veh_guard` | Exceptions & Memory | `AddVectoredExceptionHandler` catching & recovering from `PAGE_GUARD` faults and armed read-only page faults, plus strict `W^X` (`PAGE_READWRITE` -> `PAGE_EXECUTE_READ` + `FlushInstructionCache`) execution. |
| `04_vfs_async_streaming` | Async VFS & Assets | `FindFirstFileW` asset discovery, `CreateIoCompletionPort` + overlapped `ReadFile` chunked streaming of `assets/layerbench_scene.pak`, full SHA-256 verification, and negative path-traversal rejection. |
| `05_d3d12_dxgi_com` | D3D12 & DXGI COM | `CreateDXGIFactory2`, `EnumAdapters1`, `IDXGIAdapter3::QueryVideoMemoryInfo` (VRAM budget/usage), `D3D12CreateDevice`, command queue/allocator/list, descriptor heap, small-texture alignment, fence event wait, and clear/copy GPU readback. |
| `06_3d_scene_rendering` | 3D PBR Scene & SSIM | Uploads procedural meshes and mipmapped textures to D3D12, renders a 1280×720 3D scene (shadow pass, multi-light Cook-Torrance PBR, sky gradient, ACES tone mapping), reads back from GPU, verifies `SSIM >= 0.990`, and saves `layerbench_frame.png`. |
| `07_audio_spatial_48k` | 48 kHz Spatial Audio | Processes 48 kHz stereo 4-voice 3D spatialized audio (azimuth panning, ITD, Doppler shift, Schroeder reverb, peak <= 1.0, `0` NaN/Inf, `0` underruns) plus a headless-safe WASAPI shared-mode probe. |
| `08_input_window_pacing` | Window, Input, Net & Pacing | `CreateWindowExW` resize cycle (`1280x720 -> 960x540 -> 1280x720`), 4-slot `XInputGetState` probe, Winsock2 loopback TCP check, and a closed-loop 60 FPS frame pacer (`avg FPS`, `1% low`, `0.1% low`, `jitter%`). |

## Building from Source

### Prerequisites

- Rust toolchain (tested with `rustc 1.98.1` `x86_64-pc-windows-gnu` on Windows, and stable Rust on Linux for portable library/unit checks)
- Zero external crates required — `Cargo.lock` contains only workspace packages

### Commands

```powershell
# Format, lint, and run unit tests
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Build release executable, procedural asset pack, and distribution zip
cargo xtask package
```

`cargo xtask package` outputs `dist/LayerBench-v0.1.0-windows-x86_64.zip` and `dist/SHA256SUMS.txt`.

## Procedural Asset Pack (`assets/layerbench_scene.pak`)

All geometry, mipmapped textures, and 48 kHz audio stems are built from pure math at runtime or during packaging — no external binary assets are included in source control. Each `.pak` archive stores an entry table and SHA-256 checksums for every asset.

## License

Dual-licensed under either:

- MIT License ([LICENSE-MIT](LICENSE-MIT))
- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))

at your option. Copyright (c) 2026 Timothee Beghin / LayerBench Contributors.
