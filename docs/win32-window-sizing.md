# Suite 08 test plan for Win32 window sizing

[Issue #3](https://github.com/Androtim/LayerBench/issues/3) reports a client area
of 1067 × 553 instead of 1280 × 720 on a 1920 × 1080 ASUS ROG Ally. The
original reports do not include the Windows scale factor.

Run `LayerBench.exe --auto --suite 08 --out reports/window.json` on Windows
before and after the change. Record the display resolution and scale for each run.

| Case | Expected result after the change |
| --- | --- |
| 1920 × 1080 at 100% and 150% | Keep the 1280 × 720 client area if the entire window fits. |
| Work area smaller than the window, including its frame | Reduce only the dimensions that exceed the available space. |
| Minimize and restore | Restore the calculated client size. Keep the existing minimization and finite math tests. |
| Rapid resize to 1920 × 1080 and back | Calculate the target for each step, then compare it with the measured client size. |

For each case, compare the DPI and work area in the JSON report with the
Windows configuration. Compare the requested, calculated and measured client
sizes. An unexpected mismatch must still fail the test, even if the message
pump returns the correct value.

Add regression tests for an exact fit, a one-pixel overflow and a measured
size that differs from the calculated target.
