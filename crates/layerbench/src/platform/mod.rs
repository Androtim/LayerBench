//! Cross-platform backend dispatch (`win64` on Windows, `portable` stubs on Unix CI).

use crate::json::JsonValue;
use std::path::Path;

#[cfg(not(windows))]
pub mod portable;
#[cfg(windows)]
pub mod win64;

/// Result of a single conformance test suite.
#[derive(Clone, Debug)]
pub struct SuiteResult {
    pub id: &'static str,
    pub name: &'static str,
    pub passed: bool,
    pub duration_ms: f64,
    pub summary: String,
    pub details: JsonValue,
}

/// Host hardware & OS metadata collected during the run.
#[derive(Clone, Debug)]
pub struct HostMetadata {
    pub os: String,
    pub arch: String,
    pub logical_cores: u32,
    pub page_size: u32,
    pub gpu_adapter: String,
    pub gpu_vendor_id: u32,
    pub gpu_device_id: u32,
    pub vram_dedicated_mb: f64,
    pub vram_budget_mb: f64,
    pub vram_usage_mb: f64,
}

impl Default for HostMetadata {
    fn default() -> Self {
        Self {
            os: std::env::consts::OS.to_string(),
            arch: std::env::consts::ARCH.to_string(),
            logical_cores: std::thread::available_parallelism()
                .map(|n| n.get() as u32)
                .unwrap_or(1),
            page_size: 4096,
            gpu_adapter: "Unknown".to_string(),
            gpu_vendor_id: 0,
            gpu_device_id: 0,
            vram_dedicated_mb: 0.0,
            vram_budget_mb: 0.0,
            vram_usage_mb: 0.0,
        }
    }
}

/// Screenshot verification metadata produced by suite `06_3d_scene_rendering`.
#[derive(Clone, Debug, Default)]
pub struct ScreenshotMeta {
    pub path: String,
    pub width: u32,
    pub height: u32,
    pub sha256: String,
    pub ssim: f64,
}

/// Full execution output of the 8-suite conformance gauntlet.
#[derive(Clone, Debug)]
pub struct GauntletOutput {
    pub host: HostMetadata,
    pub screenshot: ScreenshotMeta,
    pub suites: Vec<SuiteResult>,
}

/// Executes all 8 conformance suites on the current platform.
pub fn run_all_suites(pak_path: &Path, screenshot_path: &Path) -> GauntletOutput {
    #[cfg(windows)]
    {
        win64::run_all_suites(pak_path, screenshot_path)
    }
    #[cfg(not(windows))]
    {
        portable::run_all_suites(pak_path, screenshot_path)
    }
}

/// Launches the interactive real-time 3D window (`--interactive`).
pub fn run_interactive(pak_path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        win64::run_interactive(pak_path)
    }
    #[cfg(not(windows))]
    {
        let _ = pak_path;
        Err("Interactive Win32 window mode requires Windows x86_64".to_string())
    }
}
