# Security Policy

## Supported Versions

| Version | Supported |
| :--- | :--- |
| `0.4.x` | Yes |
| `< 0.4.0` | No (upgrade to `0.4.x`) |

## Reporting a Vulnerability

Please **do not** report security vulnerabilities through public GitHub issues.

Instead, please email full details (affected version, reproduction steps, and
environment details) to:

- **Email:** [contact@anotherlayer.dev](mailto:contact@anotherlayer.dev)

You can expect an initial acknowledgment within **72 hours**, followed by a
triage update once the issue is reproduced and an advisory/patch timeline is
determined.

## Security Model Notes

LayerBench is a standalone conformance and stress workload:

- **Zero third-party crates:** `Cargo.lock` contains only workspace packages (`layerbench` and `xtask`), eliminating supply-chain exposure from external crate registries.
- **Intentional local self-tests:** Suites `03_exceptions_veh_guard` and `04_vfs_async_streaming` intentionally test vectored exception recovery (`PAGE_GUARD`, `PAGE_READONLY`), `W^X` executable page transitions, and path-traversal rejection inside LayerBench's own process and temporary scratch files.
- **Original procedural content only:** All meshes, textures, shaders, and 48 kHz audio stems are synthesized from math; no external unverified binary blobs are loaded without SHA-256 verification.
