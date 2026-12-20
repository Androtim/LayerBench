# Suite 08 test plan for Win32 window sizing

[Issue #3](https://github.com/Androtim/LayerBench/issues/3) reports a client area
of 1067 × 553 instead of 1280 × 720 on a 1920 × 1080 ASUS ROG Ally. The
original reports do not include the Windows scale factor.

Run these commands from the directory containing the Windows executable.
Record the display resolution, Windows scale and work area for each run.
Save the reports and screenshot separately for each configuration and build.

```powershell
.\LayerBench.exe --auto --suite 08 --out reports/window.json
.\LayerBench.exe --auto --suite 08 --torture --out reports/window-torture.json
.\LayerBench.exe --auto --out reports/layerbench-report.json --screenshot reports/layerbench_frame.png
.\LayerBench.exe --interactive
```

| Case | Expected result |
| --- | --- |
| 1920 × 1080 at 100% and 150% | Keep the 1280 × 720 client area if the entire window fits. |
| Work area smaller than the window, including its frame | Reduce only the dimensions that exceed the available space. Verify that the whole window lies inside the work area. |
| More than one monitor, with different DPI settings | Read the work area and DPI from the monitor selected by Windows for the probe. Check placement with a negative monitor origin or a taskbar at the top or left. |
| Minimize and restore | Verify that the window minimized, the frame constants stayed finite, and the window returned to its calculated client size without a corrective resize. |
| Rapid resize storm | Verify 1280 × 720 → 960 × 540 → 640 × 360 → 1920 × 1080 → 1280 × 720. The client target is calculated for each step. Torture mode runs the sequence three times. |
| Full run and interactive mode | Inspect the generated screenshot and verify interactive window creation, resizing and closing. |

For the ROG Ally case, compare the calculated client dimensions with the
measurement. A measurement of 1067 × 553 passes only if the independent
calculation also gives 1067 × 553. A one-pixel difference fails. The suite
continues to require the message echo `0x1234` and the other window checks.
The portable Rust tests exercise this comparison with synthetic work areas.

## Window diagnostics

Suite `08_input_window_pacing` adds `details.window_probe`. The existing
`details.window_resize_ok` stays a boolean. The new object contains
`dpi_context`, `units`, `dpi_context_notes`, `create`, `restore`,
`resize_steps`, `resize_error`, and `cleanup_errors`.

The probe first tries Per-Monitor V2 for its thread, then Per-Monitor V1.
It runs in the inherited thread context if neither can be set. The context
is restored after window cleanup. The report uses `per_monitor_v2`,
`per_monitor_v1`, or `inherited`. Dimensions use `physical_pixels` in the
per-monitor modes and `thread_pixels` in the inherited context. Windows can
virtualize inherited coordinates. The probe uses window and monitor queries
in that same context. `dpi` is the effective window DPI from Windows.

Each attempted size comparison reports the following fields.

| Field | Meaning |
| --- | --- |
| `dpi` | Effective window DPI at target calculation. |
| `work_area` | Monitor work rectangle as signed `[left, top, right, bottom]` in desktop coordinates. Right and bottom are exclusive. |
| `frame` | Total non-client width and height as `[width, height]`. |
| `frame_source`, `fallback_notes` | Frame query and reasons for using the fallback. |
| `requested_client`, `calculated_client`, `measured_client` | Client dimensions as `[width, height]`, respectively the original request, fitted target and measurement. |
| `clamped` | True when the fitted target reduced either requested axis. |
| `calculated_position`, `measured_outer` | Fitted top-left position and actual outer window rectangle, in signed desktop coordinates. |
| `error` | Error for this phase or step. |

The probe queries the actual window style. With Per-Monitor V2 and both DPI
APIs available, it calculates the frame with `AdjustWindowRectExForDpi`.
Otherwise it gets the frame from the difference between the outer and client
rectangles returned together by `GetWindowInfo`, before applying or comparing
the target. This accommodates Per-Monitor V1 frames whose non-client size can
use a different scale from the reported window DPI. Missing DPI data is
represented by `null`. A failed API call or unusable geometry fails the
affected check and leaves unmeasured or uncalculated values as `null`.

The `create` phase also records the numeric `echo`. The `restore` phase adds
`minimized_client`, `minimized_iconic`, `wm_size_0x0`, `finite`,
`restored_iconic`, and `restored_visible`. Its target is calculated before
minimizing, while the window still has its normal frame. A measured `[0, 0]`
is distinct from a failed query. `resize_steps` records each attempted step
through the first failure using one-based `round` and `step` fields. Earlier
steps stay available in the report. A successful resize check reports how many
steps it verified and how many used a reduced target. `resize_error` records
a resize or teardown failure and `cleanup_errors` lists individual failures
during teardown.
