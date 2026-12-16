# Contributing to LayerBench

Thank you for helping improve LayerBench!

## Core Principles

1. **Zero External Crate Dependencies:** LayerBench uses pure Rust `std` plus direct platform FFI only (`Cargo.lock` must contain zero third-party crates).
2. **Original Procedural Content Only:** All 3D meshes, textures, shaders, and 48 kHz audio stems must be procedurally generated in code from original math. Do not commit third-party or copyrighted media files.
3. **Dual-OS Build Cleanliness:** Changes must compile cleanly with zero warnings on both Windows (`x86_64`) and Linux (`ubuntu-latest` CI).

## Development Checks

Before opening a pull request, please run:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

On Windows, you can also build the standalone release bundle:

```bash
cargo xtask package
```

And run the live 8-suite conformance gauntlet:

```bash
target/release/LayerBench.exe --auto --out reports/layerbench-report.json --screenshot reports/layerbench_frame.png
```
