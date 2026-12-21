# LayerBench

**LayerBench** (v0.4.0) is a standalone, 64-bit dynamic hardware-adaptive 3D conformance, multi-resolution matrix, and heavyweight GPU/CPU/VRAM/I/O stress lab written in pure Rust (`std` + direct Win64/Linux APIs, **zero external crate dependencies**).

It runs both **natively on Windows/Linux** and **inside 64-bit Windows compatibility layers** (such as `AnotherLayer`, Wine, or Proton) to verify loader & API-Set behavior, thread synchronization & all-core scaling, vectored exception chains, 64-way IOCP overlapped file I/O, Direct3D 12 / DXGI COM multi-queue, `ExecuteIndirect` multi-batch geometry, placed-heap & closed-loop signal-driven adaptive VRAM streaming, `720p / 1080p / 1440p / 4K` PBR + ray-traced rendering, built-in `EASU + RCAS` upscaling + Auto-DRS, 48 kHz spatial & 32-voice saturation audio, input/networking, and 60 FPS frame pacing.

> **How this project is built:** LayerBench is human-directed and developed with AI coding agents, backed by human review, community contributions, zero external Rust crates, and repeatable multi-vendor GPU verification across NVIDIA, AMD, and Intel Arc hardware.

## Quick Start

### 1. Autonomous 9-Suite / 102-Check Conformance & Heavyweight Stress (`--auto` / `--heavy`)

Runs all 9 test suites (**102 granular named edge-case sub-checks** on Win64), writes a structured JSON report (`schema_version: 4`) with per-sub-check timings and resolution-matrix metrics, renders `720p`, `1080p`, `1440p`, and `4K (3840×2160)` (plus `RT OFF` & `RT ON` when hardware supports DXR), verifies deterministic CPU reference parity (`SSIM >= 0.995` at 720p), and optionally exports a `1920×1080` live HUD screenshot:

```powershell
# Default 1280x720 conformance gauntlet (9 suites / 102 checks)
.\LayerBench.exe --auto --out reports\layerbench-report.json --screenshot reports\layerbench_frame.png

# Heavy Adaptive Stress Preset (multi-million-triangle citadel via ExecuteIndirect + 80% live VRAM fill + full post-FX + RT)
.\LayerBench.exe --heavy --res 1080p --screenshot reports\layerbench_heavy_1080p.png --capture-hud reports\layerbench_hud_1080p.png
.\LayerBench.exe --heavy --res 4k    --screenshot reports\layerbench_heavy_4k.png

# Extreme Stress Preset (double geometry/lights/rays + 85% adaptive VRAM + all-core CPU stress + 64-op IOCP streaming)
.\LayerBench.exe --preset extreme --res 4k --out reports\layerbench-extreme.json

# Full 720p / 1080p / 1440p / 4K (+ RT OFF/ON) matrix with 4K frame & 1080p live HUD capture
.\LayerBench.exe --auto --res matrix --out reports\layerbench-report.json --screenshot reports\layerbench_4k.png --capture-hud reports\layerbench_hud_1080p.png

# Target a specific resolution (720p | 1080p | 1440p | 4k)
.\LayerBench.exe --auto --res 1080p --screenshot reports\layerbench_1080p.png
.\LayerBench.exe --auto --res 1440p --screenshot reports\layerbench_1440p.png
.\LayerBench.exe --auto --res 4k    --screenshot reports\layerbench_4k.png

# Fast-Traversal Streaming Stutter Mode (cold vs warm pass, dynamic streaming, PSO & descriptor churn)
.\LayerBench.exe --traversal --width 1280 --height 720 --frames 120 --report reports\traversal.json --headless
.\LayerBench.exe --preset traversal --res 1080p --frames 240 --report reports\traversal-1080p.json
```

### Frametime Consistency & Hitch Metrics

Resolution-matrix entries, Suite 08 pacing details, live HUD telemetry, and `--traversal` cold/warm pass reports include full frametime consistency and hitch telemetry while preserving all previous JSON keys:
- `low_1pct_fps` / `p99_ms` (1% low, alongside legacy `one_percent_low_fps`)
- `low_0_1pct_fps` / `p999_ms` (0.1% low, alongside legacy `point_one_percent_low_fps`)
- `low_0_01pct_fps` / `p9999_ms` (0.01% low)
- `pct_over_16_67ms` (percentage of frames > 16.667 ms)
- `pct_over_33_33ms` (percentage of frames > 33.333 ms)
- `hitch_count_33ms` and `max_frame_ms`

`--traversal` / `--preset traversal` moves the camera rapidly across distinct procedural world zones, streams dynamic vertex/index buffers and mipmapped textures from an upload staging ring to default-heap resources, retires evicted zones behind fences (`FenceRetiredPool`), switches across 4 compiled HLSL shader/PSO variants, rotates shader-visible SRV descriptors, and measures both **cold pass** (first traversal warmup) and **warm pass** (repeat traversal) while verifying zero D3D12 errors and zero leaked GPU resources. Supports `--width`, `--height`, `--frames`, `--report` (alias for `--out`), `--res`, `--screenshot`, and `--headless` / `--no-window`.

Target specific suites or run extended stress torture (`--torture`):

```powershell
# Run only Suite 01 and Suite 09
.\LayerBench.exe --auto --suite "01,09"

# Run full extended torture stress across all 9 suites / 102 sub-checks
.\LayerBench.exe --auto --torture --out reports\layerbench-report.json --screenshot reports\layerbench_frame.png
```

If `assets\layerbench_scene.pak` is not yet present next to the executable or working directory, LayerBench automatically generates it deterministically on startup.

### 2. Interactive Live 3D Stress-Lab Window (`--interactive`)

Opens a resizable Win32 + Direct3D 12 window with the real-time **Stress-Lab Control Panel** and **Telemetry Corner Widget** (rendered with an original pure-Rust 8×16 bitmap font — zero external UI libraries):

```powershell
.\LayerBench.exe --interactive

# Launch pre-configured in Heavy Stress mode at 1080p
.\LayerBench.exe --interactive --heavy --res 1080p

# Launch pre-configured for 4K with Quality EASU+RCAS upscaling, RT, and 16 point lights
.\LayerBench.exe --interactive --res 4k --upscaler quality --sharpness 70 --rt full --lights 16
```

**Interactive Controls:**
- `Tab` / `F1` (or Gamepad `B` / `Back`) — Toggle Stress-Lab Settings Overlay
- `Mouse Click` / `Up` / `Down` / `Left` / `Right` + `Enter` (or Gamepad `D-Pad` + `A`) — Edit any setting live in real time or trigger edge-case bursts
- `1` / `2` / `3` / `4` — Instant resolution switch (`1=720p`, `2=1080p`, `3=1440p`, `4=4K`)
- `W` / `A` / `S` / `D`, `Q` / `E`, `Right-Mouse Drag` + `Wheel` — Orbit & zoom 3D camera
- `Left Thumbstick` / `Triggers` (XInput) — Controller camera orbit & zoom
- `Space` — Pause / resume scene animation
- `R` — Fire live edge-case bursts (`VEH/PAGE_GUARD`, `64-Op IOCP VFS`, `0x0 Resize Recovery`)
- `Esc` — Exit cleanly

### 3. Live Editable Settings & Reproducible CLI Flags

Every Stress-Lab setting can be edited live on screen AND passed directly on the CLI:

| Setting | Live Options | CLI Flag |
| :--- | :--- | :--- |
| Resolution | `720p` / `1080p` / `1440p` / `4K` (`matrix` in `--auto`) | `--res 720p\|1080p\|1440p\|4k\|matrix` |
| Upscaler Mode | `Native (100%)` / `Quality (67%)` / `Balanced (58%)` / `Performance (50%)` | `--upscaler native\|quality\|balanced\|performance` |
| Auto-DRS | `OFF` / `ON` (closed-loop adaptive render scale) | `--auto-drs` |
| RCAS Sharpness | `0%`–`100%` (step `10%`, clickable slider) | `--sharpness 0..100` |
| Ray Tracing (RT) | `OFF` / `RT Shadows` / `RT Shd+Refl` (DXR capability gated) | `--rt off\|shadows\|full` |
| Soft Shadows | `OFF` / `Low (1-Tap)` / `High (PCF)` | `--shadows off\|low\|high` |
| Ambient Occlusion (SSAO) | `OFF` / `ON` | `--ssao on\|off` |
| Screen-Space Reflections (SSR) | `OFF` / `ON` | `--ssr on\|off` |
| Volumetric Light-Shaft Fog | `OFF` / `ON` | `--fog on\|off` |
| Temporal Anti-Aliasing (TAA) | `OFF` / `ON` | `--taa on\|off` |
| HDR Bloom + ACES Tone Map | `OFF` / `ON` | `--bloom on\|off` |
| Scene Complexity | `1x` / `4x` / `16x` / `64x` orbiting geometry clusters | `--complexity 1\|4\|16\|64` |
| Dynamic Point Lights | `2` / `8` / `16` / `32` / `64` | `--lights 0..64` |
| FPS Cap | `Unlocked` / `30` / `60` / `120` | `--fps-cap 0\|30\|60\|120` |
| VRAM Pressure Injector | `+0` / `+512` / `+1024` / `+2048` / `+4096 MiB` live GPU allocs | `--vram-mb 0..4096` |
| CPU Stress Workers | `1` / `4` / `6` / `8` / `16` / `2x Host Cores` | `--threads N` |
| 48 kHz Spatial Audio Voices | `0 (Muted)` / `4` / `16` / `32` | `--audio-voices 0..32` |
| **Workload Preset (#18)** | `Standard` / `Heavy (Dense+RT+80% VRAM)` / `Extreme (All-Core+IOCP+85%)` | `--preset standard\|heavy\|extreme`, `--heavy` |
| **Adaptive VRAM (#19)** | `OFF` / `50%` / `75%` / `80%` / `85%` / `92%` (closed-loop DXGI/Vulkan budget fill & eviction) | `--vram-target off\|50%\|75%\|80%\|85%\|92%` |
| Live Burst Actions | `[VEH/PAGE_GUARD]`, `[64-Op IOCP VFS]`, `[0x0 Resize Recovery]` | *(Interactive / `R` key)* |
| Optional Vendor Plugins | `DLSS / FSR 3 / XeSS / Frame Gen: Coming Soon (Optional Vendor Plugin)` | *(Greyed out — never faked)* |

Live Telemetry Corner (`LAYERBENCH v0.4.0 | ADAPTIVE STRESS LAB`) reports live `FPS` / `1% Low` / `0.1% Low`, `GPU ms`, `VRAM Used / Budget (MiB & %)`, `Streamed Chunks Resident / Evicted`, `Triangles/frame` & `Draws / Indirect Batches`, and `Active CPU Workers (N / Total Cores)` + live IOCP MB/s.

## Sample `LayerBench.exe --auto --res matrix` Output

```text
====================================================================================================
 LayerBench v0.3.0 [AUTO+MATRIX] | windows/x86_64 | 24 cores | GPU: NVIDIA GeForce RTX 4060 Ti | VRAM: 16/7181 MiB
====================================================================================================
 Suite ID                       | Status | Checks  | Time (ms) | Details
--------------------------------+--------+---------+-----------+------------------------------------
 01_pe64_loader_tls             | PASS   | 10/10   |      2.16 | base=0x7ff68d4e0000, 10/10 checks OK (3-frame .pdata, FLS dtors=7)
 02_cpu_threads_sync            | PASS   | 10/10   |     81.96 | 24 cores, 48 workers (2x), 10/10 checks OK
 03_exceptions_veh_guard        | PASS   | 9/9     |      2.57 | 1GiB VM, 4-thread GUARD=16, W^X=0x42544c42, 9/9 checks OK
 04_vfs_async_streaming         | PASS   | 10/10   |      6.91 | 470 KiB (64-way IOCP/118 chunks), 10/10 checks OK
 05_d3d12_dxgi_com              | PASS   | 12/12   |    284.25 | NVIDIA GeForce RTX 4060 Ti (16/7181 MiB), 12/12 checks OK
 06_3d_scene_rendering_shaders  | PASS   | 15/15   |   3519.18 | 1280x720 SSIM=0.9996, Matrix(720p..4K) OK, 15/15 checks OK
 07_audio_spatial_48k           | PASS   | 9/9     |    132.53 | 48kHz, 32-voice sat + WASAPI (endpoint-active (48000Hz/2ch)), 9/9 checks OK
 08_input_window_pacing         | PASS   | 11/11   |   2090.70 | Resize/0x0 OK, WS2 TCP+UDP OK, 60.0 FPS (jitter=0.00%), 11/11 checks OK
----------------------------------------------------------------------------------------------------
 RESULT: 8/8 Suites PASS | 86/86 Checks PASS | Total: 6120.27 ms | Report: reports/layerbench-report.json
 FRAME : reports/layerbench_4k.png (3840x2160, SSIM=0.9819)
 HUD   : reports/layerbench_hud_1080p.png (1920x1080 Live HUD + Stress Lab)
====================================================================================================
```

## Running Inside a Compatibility Layer

Because `LayerBench.exe` is a single, self-contained 64-bit Windows executable with zero external DLL/crate dependencies beyond standard Windows system DLLs (`kernel32`, `user32`, `gdi32`, `ole32`, `bcrypt`, `ws2_32`, plus dynamic `d3d12`, `dxgi`, `d3dcompiler_47`, `xinput1_4`), you can launch it directly inside your compatibility layer:

```bash
# Example inside a compatibility layer (e.g. AnotherLayer)
al-run LayerBench.exe --auto --res matrix --out reports/layerbench-report.json --screenshot reports/layerbench_4k.png --capture-hud reports/layerbench_hud_1080p.png
```

Compare `reports/layerbench-report.json` (which records every single sub-check's `id`, `name`, `passed`, `duration_ms`, `metric`, and `resolution_matrix` entry) and rendered PNGs against native Windows to pinpoint exact edge-case divergences.

## Complete 102 Edge-Case Sub-Check Matrix

| Suite ID | Checks | Granular Edge Cases Verified |
| :--- | :---: | :--- |
| `01_pe64_loader_tls` | **10** | Live PE64 base & DOS/NT signature; `DYNAMIC_BASE` + `NX_COMPAT` + `HIGH_ENTROPY_VA`; `.reloc` directory bounds & block walk; 3-frame nested `.pdata` `RtlLookupFunctionEntry` + `UNWIND_INFO`; `LoadLibraryW` / `GetProcAddress` forwarding + API-Set (`api-ms-win-core-synch-l1-2-0.dll` / `kernelbase.dll`); negative missing-DLL / missing-export errors; dynamic `TlsAlloc`/`Set`/`Get`/`Free` across worker threads; `FlsAlloc` multi-thread destructor ordering (`>= 6` threads + `FlsFree`); `BCryptGenRandom` statistical Shannon entropy & non-repeat; static `thread_local!` TLS isolation. |
| `02_cpu_threads_sync` | **10** | `GetSystemInfo` + `GetLogicalProcessorInformationEx` topology; **2x-core oversubscription torture** (0 starvation); `SRWLock` exclusive + shared reader contention (0 torn reads); `ConditionVariable` `WakeConditionVariable` ring vs `WakeAllConditionVariable` thundering herd; `WaitOnAddress` + `WakeByAddressSingle`/`All` + `ERROR_TIMEOUT`; `WaitForMultipleObjects` (`bWaitAll=FALSE`/`TRUE`, 0 ms poll, short timeout); `CreateSemaphoreW`/`ReleaseSemaphore` ring + overflow error; `QueryPerformanceCounter` cross-thread monotonicity across 16 threads (0 backwards ticks); `CreateWaitableTimerExW` high-res timer accuracy; `TlsAlloc` `64+` concurrent slot burst & clean free. |
| `03_exceptions_veh_guard` | **9** | `VirtualAlloc(MEM_RESERVE)` `1 GiB` -> incremental `MEM_COMMIT` -> `MEM_DECOMMIT` -> `MEM_RELEASE`; strict `W^X` (`RW -> RX` + `FlushInstructionCache`, execute stub, never `RWX`); `PAGE_GUARD` one-shot auto-clear + re-arm across **4 concurrent threads**; `PAGE_READONLY` write-fault catch & recovery; stacked VEH handler priority order (`First=1` LIFO vs `First=0` tail `[1, 2, 3]`); `RemoveVectoredExceptionHandler` clean unregister (`[2, 3]`); `HeapCreate`/`HeapAlloc`/`HeapReAlloc`/`HeapFree` fragmentation torture (`2,000+` mixed 16 B–64 KiB allocs); 64 KiB allocation granularity check; zero unhandled traps audit. |
| `04_vfs_async_streaming` | **10** | `FindFirstFileW`/`FindNextFileW` wildcard enumeration (`*.pak` + negative `*.nope`); `GetFileAttributesExW` / `GetFileSizeEx` consistency; `CreateIoCompletionPort` **64 concurrent in-flight overlapped reads**; `CancelIoEx` mid-flight cancellation (`ERROR_OPERATION_ABORTED`); unaligned offset (`13`) & odd-length (`4099`) read; `0`-byte, straddling-EOF & past-EOF boundary reads; Windows case-insensitive & slash path equivalence; UTF-16 Unicode temp filename round-trip; path-traversal escape rejection (`..`, drive-letter, absolute, NUL); full PAK SHA-256 entry verification. |
| `05_d3d12_dxgi_com` | **12** | `CreateDXGIFactory2` + `EnumAdapters1` non-WARP hardware discovery; `IDXGIAdapter3::QueryVideoMemoryInfo` live VRAM budget; `D3D12CreateDevice` feature-level & binding/heap/wave tier probe; multi-queue creation (`DIRECT` + `COMPUTE` + `COPY`); cross-queue `ID3D12Fence` ping-pong (`COPY -> COMPUTE -> DIRECT -> COPY`); **4 KiB small-texture alignment** (`64x64`, `32x32`); NPOT & extreme dimensions (`1x1`, `333x197`, `1024x1024`); `CreateHeap` + `CreatePlacedResource` aliased & sub-allocated resources; full barrier chain (`COMMON -> COPY_DEST -> COPY_SOURCE -> RENDER_TARGET -> PRESENT`); live GPU `ClearRenderTargetView` + `CopyResource` readback; VRAM surge + COM refcount symmetry (`0` leaks); **DXR `OPTIONS5` + `ID3D12Device5` raytracing capability probe**. |
| `06_3d_scene_rendering_shaders` | **15** | `1280x720` procedural PBR D3D12 render + readback (`SSIM >= 0.995`, saves `layerbench_frame.png`); 5-angle dynamic camera flythrough; multi-light shadow + ACES HDR edge cases (`0 NaN/Inf`); live GPU `cs_5_0` shader math corner suite (`NaN`, `+Inf`, `-Inf`, `-0.0`, subnormal, `BFE`/`BFI`, `frexp`/`ldexp`); `Wave32` vs `Wave64` subgroup ballot & prefix-sum deterministic parity; `ExecuteIndirect` draw bounds & zero-count clamping; **4K (`3840x2160`) offscreen render & clean teardown**; 5-level mip-chain GPU `SampleLevel` verification; `1024x1024` `D32_FLOAT` shadow depth span check; consecutive PNG SHA-256 bit-exact repeatability; **multi-resolution matrix (`720p/1080p/1440p/4K` + RT OFF/ON)**; **built-in `EASU+RCAS` upscaler (`67%/58%/50%`)**; **post-FX stack (`SSAO`, `SSR`, `VolFog`, `TAA`, `Bloom+ACES`, `4x` complexity, `32` lights)**; **GPU ray-traced shadows & reflections**; **1080p pure-std HUD + Stress-Lab live composite**. |
| `07_audio_spatial_48k` | **9** | 48 kHz azimuth panning (`> 12 dB` L/R isolation); Doppler pitch-shift strict monotonicity; Schroeder reverb 500 ms tail decay; **32-voice simultaneous saturation torture** (`tanh` limiter peak `<= 1.0`, `0` NaN/wrap); rapid voice spawn/kill click-free envelope check; `10,000`-cycle ring-buffer wraparound integrity; 48 kHz 2ch 4-voice spatial mix; live WASAPI shared-mode `48000 Hz` endpoint verification; `0` underruns & real-time budget verification. |
| `08_input_window_pacing` | **11** | `CreateWindowExW` + message pump responsiveness; **`0x0` minimized window survival** (`SW_MINIMIZE`, zero div-by-zero); rapid multi-size resize storm (`1280x720 -> 960x540 -> 640x360 -> 1920x1080 -> 1280x720`); `XInputGetState` 4-slot poll; `XInputSetState` zero-rumble safety check; Winsock2 `127.0.0.1` TCP loopback echo; Winsock2 `127.0.0.1` UDP loopback echo; Winsock2 non-blocking `WSAEWOULDBLOCK` / refused socket error safety (`0` hangs); closed-loop 60 FPS waitable-timer frame pacer (`avg`, `1% low`, `0.1% low`, `jitter < 4%`); **live Stress-Lab settings mutation storm (`720p..4K`, VRAM `+256->0 MiB`, Auto-DRS, CPU/Audio pools)**; **HUD layout, mouse hit-test & nav verification (`720p..4K`, 0 overlaps)**. |
| `09_heavy_adaptive_stress` | **16** | Procedural million-triangle citadel geometry & 32-batch indirect plan; **`ExecuteIndirect` multi-batch drawIndexed signature & Slot-1 instance IDs**; **`ExecuteIndirect` GPU `CountBuffer` clamping**; **compute CS UAV indirect-argument buffer generation**; 4K/2K/1K mipmapped PBR tile + 16 MiB storage buffer upload; live DXGI VRAM signal delta check; closed-loop proportional VRAM ramp; **bidirectional VRAM pressure eviction**; **headroom recovery & re-streaming**; active rotating shader sampling across streamed PBR tiles; **Heavy preset `720p` & `1080p` multi-million-triangle renders**; **Extreme preset double-geometry + 64-light + 2x ray/step render**; all-core `available_parallelism()` CPU scaling; **continuous 64-op overlapped IOCP streaming**; clean adaptive VRAM heap teardown (`0` leaks). |

## Building & Policy Checks from Source

### Prerequisites

- Rust toolchain (`rustc 1.98.1` `x86_64-pc-windows-gnu` on Windows, and stable Rust on Linux for portable library/unit checks)
- Zero external crates required — `Cargo.lock` contains only workspace packages (`layerbench` and `xtask`)

### Commands

```powershell
# Format, lint, unit tests, and repository policy firewall
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run --package xtask -- policy

# Build release executable, procedural asset pack, and distribution archive
cargo run --package xtask -- package
```

`cargo xtask package` outputs `dist/LayerBench-v0.4.0-windows-x86_64.zip` on Windows or `dist/LayerBench-v0.4.0-linux-x86_64.tar.gz` on Linux alongside `dist/SHA256SUMS.txt`.

## Procedural Asset Pack (`assets/layerbench_scene.pak`)

All geometry, mipmapped textures, and 48 kHz audio stems are built from pure math at runtime or during packaging — zero external or copyrighted media assets are included in source control. Each `.pak` archive stores an entry table and SHA-256 checksums for every asset.

## Governance, Security & Credits

- **License:** Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE) at your option (`deny.toml` enforces permissive licensing only).
- **Code of Conduct:** [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md)
- **Security Policy:** [SECURITY.md](SECURITY.md) (`contact@anotherlayer.dev`)
- **Contributing:** [CONTRIBUTING.md](CONTRIBUTING.md)
- **Credits:** [CREDITS.md](CREDITS.md) — Copyright (c) 2026 Timothee Beghin (`@Androtim`) / LayerBench Contributors.
