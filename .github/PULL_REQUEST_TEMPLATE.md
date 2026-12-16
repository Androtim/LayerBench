## Summary

<!-- Briefly describe what this PR adds, fixes, or improves. -->

## Related Issue

<!-- Link any issue (e.g. Fixes #12). -->

## Pre-Merge Verification Checklist

- [ ] **Zero external crates:** `Cargo.lock` contains only workspace crates (`layerbench`, `xtask`)
- [ ] **100% procedural & clean:** Zero commercial/copyrighted assets or forbidden legacy strings
- [ ] `cargo fmt --all -- --check` passes
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` passes
- [ ] `cargo test --workspace` passes
- [ ] `cargo run --package xtask -- policy` passes
- [ ] On Windows: `LayerBench.exe --auto --out reports/layerbench-report.json --screenshot reports/layerbench_frame.png` passes all checks and visual screenshot was inspected
- [ ] Attribution added to `CREDITS.md` (if external contribution or reported repro)
