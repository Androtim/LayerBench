# LayerBench

**LayerBench** is a standalone, 64-bit interactive 3D conformance and edge-case torture workload written in pure Rust (`std` + direct Win64 APIs, **zero external crate dependencies**).

It runs both **natively on Windows** and **inside 64-bit Windows compatibility layers** (such as `AnotherLayer`, Wine, or Proton) to verify loader & API-Set behavior, thread synchronization & oversubscription, vectored exception chains, 64-way IOCP overlapped file I/O, Direct3D 12 / DXGI COM multi-queue & placed-heap execution, 3D PBR + 4K + GPU shader edge cases, 48 kHz spatial & 32-voice saturation audio, input/networking, and 60 FPS frame pacing.

## Quick Start

### 1. Autonomous 8-Suite / 78-Check Gauntlet (`--auto`)

Runs all 8 test suites (**78 granular named edge-case sub-checks** on Win64), writes a structured JSON report (`schema_version: 2`) with per-sub-check timings and metrics, renders a 1280×720 3D PBR scene via Direct3D 12, verifies it against a deterministic CPU reference (`SSIM >= 0.995`), and prints a Pass/Fail table:

```powershell
.\LayerBench.exe --auto --out reports\layerbench-report.json --screenshot reports\layerbench_frame.png
```

Target specific suites or run extended stress torture (`--torture`):

```powershell
# Run only Suite 01 and Suite 07
.\LayerBench.exe --auto --suite "01,07"

# Run full extended torture stress across all 8 suites / 78 sub-checks
.\LayerBench.exe --auto --torture --out reports\layerbench-report.json --screenshot reports\layerbench_frame.png
```

If `assets\layerbench_scene.pak` is not yet present next to the executable or working directory, LayerBench automatically generates it deterministically on startup.

### 2. Interactive Live 3D Window (`--interactive`)

Opens a resizable Win32 window displaying the real-time 3D architectural scene with live FPS and VRAM stats in the window title bar:

```powershell
.\LayerBench.exe --interactive
```

**Interactive Controls:**
- `W` / `A` / `S` / `D` or Arrow Keys — Orbit & zoom camera (`Q`/`E` zoom)
- `Left Thumbstick` / `Triggers` (XInput) — Controller camera orbit & zoom
- `Space` — Pause / resume scene rotation
- `R` — Run an on-demand edge-case burst (synchronization, guard-page check, audio DSP, VRAM query)
- `Esc` — Exit

## Sample `LayerBench.exe --auto` Output

```text
====================================================================================================
 LayerBench v0.2.0 [AUTO] | windows/x86_64 | 24 cores | GPU: NVIDIA GeForce RTX 4060 Ti | VRAM: 16/7181 MiB
====================================================================================================
 Suite ID                       | Status | Checks  | Time (ms) | Details
--------------------------------+--------+---------+-----------+------------------------------------
 01_pe64_loader_tls             | PASS   | 10/10   |      3.20 | base=0x7ff7e8a50000, 10/10 checks OK (3-frame .pdata, FLS dtors=7)
 02_cpu_threads_sync            | PASS   | 10/10   |     60.41 | 24 cores, 48 workers (2x), 10/10 checks OK
 03_exceptions_veh_guard        | PASS   | 9/9     |      2.55 | 1GiB VM, 4-thread GUARD=16, W^X=0x42544c42, 9/9 checks OK
 04_vfs_async_streaming         | PASS   | 10/10   |     12.20 | 470 KiB (64-way IOCP/118 chunks), 10/10 checks OK
 05_d3d12_dxgi_com              | PASS   | 11/11   |    271.16 | NVIDIA GeForce RTX 4060 Ti (16/7181 MiB), 11/11 checks OK
 06_3d_scene_rendering_shaders  | PASS   | 10/10   |   1324.30 | 1280x720 SSIM=0.9996, 4K OK, 10/10 checks OK
 07_audio_spatial_48k           | PASS   | 9/9     |    133.90 | 48kHz, 32-voice sat + WASAPI (endpoint-active (48000Hz/2ch)), 9/9 checks OK
 08_input_window_pacing         | PASS   | 9/9     |   1592.51 | Resize/0x0 OK, WS2 TCP+UDP OK, 60.0 FPS (jitter=0.00%), 9/9 checks OK
----------------------------------------------------------------------------------------------------
 RESULT: 8/8 Suites PASS | 78/78 Checks PASS | Total: 3400.24 ms | Report: reports/layerbench-report.json
 FRAME : reports/layerbench_frame.png (1280x720, SSIM=0.9996, SHA-256=d1b4e5b2cf23ccab4e40b0c45c25f1cdfb9abed7d0cd91089831bd1ad3d325cc)
====================================================================================================
```

## Running Inside a Compatibility Layer

Because `LayerBench.exe` is a single, self-contained 64-bit Windows executable with zero external DLL/crate dependencies beyond standard Windows system DLLs (`kernel32`, `user32`, `gdi32`, `ole32`, `bcrypt`, `ws2_32`, plus dynamic `d3d12`, `dxgi`, `d3dcompiler_47`, `xinput1_4`), you can launch it directly inside your compatibility layer:

```bash
# Example inside a compatibility layer (e.g. AnotherLayer)
al-run LayerBench.exe --auto --out reports/layerbench-report.json --screenshot reports/layerbench_frame.png
```

Compare `reports/layerbench-report.json` (which records every single sub-check's `id`, `name`, `passed`, `duration_ms`, and `metric`) and `reports/layerbench_frame.png` against native Windows to pinpoint exact edge-case divergences.

## Complete 78 Edge-Case Sub-Check Matrix

| Suite ID | Checks | Granular Edge Cases Verified |
| :--- | :---: | :--- |
| `01_pe64_loader_tls` | **10** | Live PE64 base & DOS/NT signature; `DYNAMIC_BASE` + `NX_COMPAT` + `HIGH_ENTROPY_VA`; `.reloc` directory bounds & block walk; 3-frame nested `.pdata` `RtlLookupFunctionEntry` + `UNWIND_INFO`; `LoadLibraryW` / `GetProcAddress` forwarding + API-Set (`api-ms-win-core-synch-l1-2-0.dll` / `kernelbase.dll`); negative missing-DLL / missing-export errors; dynamic `TlsAlloc`/`Set`/`Get`/`Free` across worker threads; `FlsAlloc` multi-thread destructor ordering (`>= 6` threads + `FlsFree`); `BCryptGenRandom` statistical Shannon entropy & non-repeat; static `thread_local!` TLS isolation. |
| `02_cpu_threads_sync` | **10** | `GetSystemInfo` + `GetLogicalProcessorInformationEx` topology; **2x-core oversubscription torture** (0 starvation); `SRWLock` exclusive + shared reader contention (0 torn reads); `ConditionVariable` `WakeConditionVariable` ring vs `WakeAllConditionVariable` thundering herd; `WaitOnAddress` + `WakeByAddressSingle`/`All` + `ERROR_TIMEOUT`; `WaitForMultipleObjects` (`bWaitAll=FALSE`/`TRUE`, 0 ms poll, short timeout); `CreateSemaphoreW`/`ReleaseSemaphore` ring + overflow error; `QueryPerformanceCounter` cross-thread monotonicity across 16 threads (0 backwards ticks); `CreateWaitableTimerExW` high-res timer accuracy; `TlsAlloc` `64+` concurrent slot burst & clean free. |
| `03_exceptions_veh_guard` | **9** | `VirtualAlloc(MEM_RESERVE)` `1 GiB` -> incremental `MEM_COMMIT` -> `MEM_DECOMMIT` -> `MEM_RELEASE`; strict `W^X` (`RW -> RX` + `FlushInstructionCache`, execute stub, never `RWX`); `PAGE_GUARD` one-shot auto-clear + re-arm across **4 concurrent threads**; `PAGE_READONLY` write-fault catch & recovery; stacked VEH handler priority order (`First=1` LIFO vs `First=0` tail `[1, 2, 3]`); `RemoveVectoredExceptionHandler` clean unregister (`[2, 3]`); `HeapCreate`/`HeapAlloc`/`HeapReAlloc`/`HeapFree` fragmentation torture (`2,000+` mixed 16 B–64 KiB allocs); 64 KiB allocation granularity check; zero unhandled traps audit. |
| `04_vfs_async_streaming` | **10** | `FindFirstFileW`/`FindNextFileW` wildcard enumeration (`*.pak` + negative `*.nope`); `GetFileAttributesExW` / `GetFileSizeEx` consistency; `CreateIoCompletionPort` **64 concurrent in-flight overlapped reads**; `CancelIoEx` mid-flight cancellation (`ERROR_OPERATION_ABORTED`); unaligned offset (`13`) & odd-length (`4099`) read; `0`-byte, straddling-EOF & past-EOF boundary reads; Windows case-insensitive & slash path equivalence; UTF-16 Unicode temp filename round-trip; path-traversal escape rejection (`..`, drive-letter, absolute, NUL); full PAK SHA-256 entry verification. |
| `05_d3d12_dxgi_com` | **11** | `CreateDXGIFactory2` + `EnumAdapters1` non-WARP hardware discovery; `IDXGIAdapter3::QueryVideoMemoryInfo` live VRAM budget; `D3D12CreateDevice` feature-level & binding/heap/wave tier probe; multi-queue creation (`DIRECT` + `COMPUTE` + `COPY`); cross-queue `ID3D12Fence` ping-pong (`COPY -> COMPUTE -> DIRECT -> COPY`); **4 KiB small-texture alignment** (`64x64`, `32x32`); NPOT & extreme dimensions (`1x1`, `333x197`, `1024x1024`); `CreateHeap` + `CreatePlacedResource` aliased & sub-allocated resources; full barrier chain (`COMMON -> COPY_DEST -> COPY_SOURCE -> RENDER_TARGET -> PRESENT`); live GPU `ClearRenderTargetView` + `CopyResource` readback; VRAM surge + COM refcount symmetry (`0` leaks). |
| `06_3d_scene_rendering_shaders` | **10** | `1280x720` procedural PBR D3D12 render + readback (`SSIM >= 0.995`, saves `layerbench_frame.png`); 5-angle dynamic camera flythrough (distinct non-blank hashes); multi-light shadow + ACES HDR edge cases (`0 NaN/Inf`); live GPU `cs_5_0` shader math corner suite (`NaN`, `+Inf`, `-Inf`, `-0.0`, subnormal, `BFE`/`BFI`, `frexp`/`ldexp`); `Wave32` vs `Wave64` subgroup ballot & prefix-sum deterministic parity; `ExecuteIndirect` draw bounds & zero-count clamping; **4K (`3840x2160`) offscreen render & clean teardown**; 5-level mip-chain GPU `SampleLevel` verification; `1024x1024` `D32_FLOAT` shadow depth span check; consecutive PNG SHA-256 bit-exact repeatability. |
| `07_audio_spatial_48k` | **9** | 48 kHz azimuth panning (`> 12 dB` L/R isolation); Doppler pitch-shift strict monotonicity; Schroeder reverb 500 ms tail decay; **32-voice simultaneous saturation torture** (`tanh` limiter peak `<= 1.0`, `0` NaN/wrap); rapid voice spawn/kill click-free envelope check; `10,000`-cycle ring-buffer wraparound integrity; 48 kHz 2ch 4-voice spatial mix; live WASAPI shared-mode `48000 Hz` endpoint verification; `0` underruns & real-time budget verification. |
| `08_input_window_pacing` | **9** | `CreateWindowExW` + message pump responsiveness; **`0x0` minimized window survival** (`SW_MINIMIZE`, zero div-by-zero); rapid multi-size resize storm (`1280x720 -> 960x540 -> 640x360 -> 1920x1080 -> 1280x720`); `XInputGetState` 4-slot poll; `XInputSetState` zero-rumble safety check; Winsock2 `127.0.0.1` TCP loopback echo; Winsock2 `127.0.0.1` UDP loopback echo; Winsock2 non-blocking `WSAEWOULDBLOCK` / refused socket error safety (`0` hangs); closed-loop 60 FPS waitable-timer frame pacer (`avg`, `1% low`, `0.1% low`, `jitter < 4%`). |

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

`cargo xtask package` outputs `dist/LayerBench-v0.2.0-windows-x86_64.zip` on Windows or `dist/LayerBench-v0.2.0-linux-x86_64.tar.gz` on Linux alongside `dist/SHA256SUMS.txt`.

## Procedural Asset Pack (`assets/layerbench_scene.pak`)

All geometry, mipmapped textures, and 48 kHz audio stems are built from pure math at runtime or during packaging — zero external or copyrighted media assets are included in source control. Each `.pak` archive stores an entry table and SHA-256 checksums for every asset.

## Governance, Security & Credits

- **License:** Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE) at your option (`deny.toml` enforces permissive licensing only).
- **Code of Conduct:** [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md)
- **Security Policy:** [SECURITY.md](SECURITY.md) (`contact@anotherlayer.dev`)
- **Contributing:** [CONTRIBUTING.md](CONTRIBUTING.md)
- **Credits:** [CREDITS.md](CREDITS.md) — Copyright (c) 2026 Timothee Beghin (`@Androtim`) / LayerBench Contributors.
