//! Cross-platform backend dispatch (`win64` on Windows, `portable` runners on Unix CI).

use crate::json::JsonValue;
use crate::lab::{LabSettings, ResolutionMatrixEntry, ResolutionTarget};
use std::path::{Path, PathBuf};
use std::time::Instant;

#[cfg(not(windows))]
pub mod portable;
#[cfg(windows)]
pub mod win64;
#[cfg(any(windows, test))]
mod window_probe;

pub const ALL_SUITE_IDS: [&str; 9] = [
    "01_pe64_loader_tls",
    "02_cpu_threads_sync",
    "03_exceptions_veh_guard",
    "04_vfs_async_streaming",
    "05_d3d12_dxgi_com",
    "06_3d_scene_rendering_shaders",
    "07_audio_spatial_48k",
    "08_input_window_pacing",
    "09_heavy_adaptive_stress",
];

/// Execution options for the conformance gauntlet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunOptions {
    pub suite_filter: Option<String>,
    pub torture: bool,
    pub res_target: ResolutionTarget,
    pub settings: LabSettings,
    pub capture_hud: Option<PathBuf>,
}

/// Result of a single granular sub-check inside a conformance suite.
#[derive(Clone, Debug)]
pub struct SubCheckResult {
    pub id: &'static str,
    pub name: &'static str,
    pub passed: bool,
    pub duration_ms: f64,
    pub metric: String,
}

/// Result of a single conformance test suite.
#[derive(Clone, Debug)]
pub struct SuiteResult {
    pub id: &'static str,
    pub name: &'static str,
    pub passed: bool,
    pub duration_ms: f64,
    pub summary: String,
    pub checks: Vec<SubCheckResult>,
    pub details: JsonValue,
}

/// Shared sub-check timer and accumulator used across all 8 suites.
#[derive(Debug, Default)]
pub struct CheckRecorder {
    pub checks: Vec<SubCheckResult>,
}

impl CheckRecorder {
    pub fn with_capacity(cap: usize) -> Self {
        Self {
            checks: Vec::with_capacity(cap),
        }
    }

    /// Executes one named sub-check, recording pass/fail, elapsed milliseconds, and metric text.
    pub fn record<F>(&mut self, id: &'static str, name: &'static str, f: F)
    where
        F: FnOnce() -> Result<String, String>,
    {
        let start = Instant::now();
        let (passed, metric) = match f() {
            Ok(m) => (true, m),
            Err(e) => (false, e),
        };
        let duration_ms = start.elapsed().as_secs_f64() * 1000.0;
        self.checks.push(SubCheckResult {
            id,
            name,
            passed,
            duration_ms,
            metric,
        });
    }

    pub fn passed_count(&self) -> usize {
        self.checks.iter().filter(|c| c.passed).count()
    }

    pub fn all_passed(&self) -> bool {
        !self.checks.is_empty() && self.checks.iter().all(|c| c.passed)
    }

    pub fn failure_summary(&self) -> String {
        self.checks
            .iter()
            .filter(|c| !c.passed)
            .map(|c| format!("{}: {}", c.id, c.metric))
            .collect::<Vec<_>>()
            .join("; ")
    }
}

/// Returns true if `suite_id` matches the optional comma-separated case-insensitive filter.
pub fn suite_matches_filter(suite_id: &str, filter: Option<&str>) -> bool {
    let Some(raw) = filter else {
        return true;
    };
    let suite_lower = suite_id.to_ascii_lowercase();
    for token in raw.split(',').map(str::trim).filter(|t| !t.is_empty()) {
        if token.chars().all(|c| c.is_ascii_digit()) {
            if let Ok(num) = token.parse::<u32>() {
                let prefix = format!("{num:02}_");
                if suite_lower.starts_with(&prefix) {
                    return true;
                }
            }
            continue;
        }
        let tok_lower = token.to_ascii_lowercase();
        if suite_lower.contains(&tok_lower) {
            return true;
        }
    }
    false
}

/// Validates that a `--suite <filter>` matches at least one suite ID.
pub fn validate_suite_filter(filter: &str) -> Result<(), String> {
    let has_tokens = filter.split(',').any(|t| !t.trim().is_empty());
    if !has_tokens {
        return Err("--suite filter cannot be empty".to_string());
    }
    if ALL_SUITE_IDS
        .iter()
        .any(|id| suite_matches_filter(id, Some(filter)))
    {
        Ok(())
    } else {
        Err(format!(
            "No suites matched filter '{filter}'. Valid suites: {}",
            ALL_SUITE_IDS.join(", ")
        ))
    }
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
    pub rt_supported: bool,
    pub rt_tier: u32,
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
            rt_supported: false,
            rt_tier: 0,
        }
    }
}

/// Screenshot verification metadata produced by suite `06_3d_scene_rendering_shaders`.
#[derive(Clone, Debug, Default)]
pub struct ScreenshotMeta {
    pub path: String,
    pub width: u32,
    pub height: u32,
    pub sha256: String,
    pub ssim: f64,
}

/// Full execution output of the conformance gauntlet.
#[derive(Clone, Debug)]
pub struct GauntletOutput {
    pub host: HostMetadata,
    pub screenshot: ScreenshotMeta,
    pub matrix: Vec<ResolutionMatrixEntry>,
    pub suites: Vec<SuiteResult>,
}

/// Executes selected (or all) conformance suites on the current platform.
pub fn run_all_suites(
    pak_path: &Path,
    screenshot_path: &Path,
    opts: &RunOptions,
) -> GauntletOutput {
    #[cfg(windows)]
    {
        win64::run_all_suites(pak_path, screenshot_path, opts)
    }
    #[cfg(not(windows))]
    {
        portable::run_all_suites(pak_path, screenshot_path, opts)
    }
}

/// Launches the interactive real-time 3D window (`--interactive`).
pub fn run_interactive(pak_path: &Path, settings: &LabSettings) -> Result<(), String> {
    #[cfg(windows)]
    {
        win64::run_interactive(pak_path, settings)
    }
    #[cfg(not(windows))]
    {
        let _ = (pak_path, settings);
        Err("Interactive Win32 window mode requires Windows x86_64".to_string())
    }
}

/// Runs the fast-traversal streaming stutter benchmark (`--traversal` / `--preset traversal`).
pub fn run_traversal(
    config: &crate::traversal::TraversalConfig,
    screenshot_path: Option<&Path>,
) -> crate::traversal::TraversalReport {
    #[cfg(windows)]
    {
        win64::run_traversal(config, screenshot_path)
    }
    #[cfg(not(windows))]
    {
        portable::run_traversal(config, screenshot_path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suite_filter_matches_prefixes_and_lists() {
        assert!(suite_matches_filter("01_pe64_loader_tls", Some("01")));
        assert!(suite_matches_filter("01_pe64_loader_tls", Some("1,7")));
        assert!(!suite_matches_filter("05_d3d12_dxgi_com", Some("1,7")));
        assert!(suite_matches_filter(
            "06_3d_scene_rendering_shaders",
            Some("06_3d_scene_rendering")
        ));
        assert!(suite_matches_filter(
            "07_audio_spatial_48k",
            Some("01,audio")
        ));
        assert!(!suite_matches_filter("02_cpu_threads_sync", Some("audio")));
        assert!(validate_suite_filter("05,08").is_ok());
        assert!(validate_suite_filter("nonexistent_suite").is_err());
    }
}
