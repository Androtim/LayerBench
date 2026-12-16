//! CLI options parsing, gauntlet orchestration, JSON report generation, and console table printing.

use crate::json::JsonValue;
use crate::pak::write_deterministic_pak;
use crate::platform::{self, GauntletOutput, RunOptions, validate_suite_filter};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const LAYERBENCH_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Parsed CLI command mode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CliMode {
    Help,
    Version,
    Auto {
        out_json: PathBuf,
        screenshot: PathBuf,
        pak_path: PathBuf,
        suite_filter: Option<String>,
        torture: bool,
    },
    Interactive {
        pak_path: PathBuf,
    },
    GeneratePak {
        pak_path: PathBuf,
    },
}

/// Resolves default `assets/layerbench_scene.pak` from cwd or executable directory.
pub fn default_pak_path() -> PathBuf {
    let cwd_pak = PathBuf::from("assets").join("layerbench_scene.pak");
    if cwd_pak.exists() {
        return cwd_pak;
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let exe_pak = dir.join("assets").join("layerbench_scene.pak");
        if exe_pak.exists() {
            return exe_pak;
        }
    }
    cwd_pak
}

/// Parses command-line arguments cleanly.
pub fn parse_args<I, S>(args: I) -> Result<CliMode, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let raw: Vec<String> = args.into_iter().map(|s| s.as_ref().to_string()).collect();
    if raw.len() <= 1 {
        return Ok(CliMode::Help);
    }

    let mut want_auto = false;
    let mut want_interactive = false;
    let mut want_gen_pak = false;
    let mut torture = false;
    let mut suite_filter: Option<String> = None;
    let mut out_json = PathBuf::from("reports").join("layerbench-report.json");
    let mut screenshot = PathBuf::from("reports").join("layerbench_frame.png");
    let mut pak_path = None;

    let mut i = 1usize;
    while i < raw.len() {
        match raw[i].as_str() {
            "-h" | "--help" => return Ok(CliMode::Help),
            "-V" | "--version" => return Ok(CliMode::Version),
            "--auto" => want_auto = true,
            "--interactive" => want_interactive = true,
            "--generate-pak" => want_gen_pak = true,
            "--torture" => {
                torture = true;
                want_auto = true;
            }
            "--suite" => {
                i += 1;
                if i >= raw.len() {
                    return Err("--suite requires a suite ID or substring filter".to_string());
                }
                validate_suite_filter(&raw[i])?;
                suite_filter = Some(raw[i].clone());
                want_auto = true;
            }
            "--out" => {
                i += 1;
                if i >= raw.len() {
                    return Err("--out requires a file path".to_string());
                }
                out_json = PathBuf::from(&raw[i]);
            }
            "--screenshot" => {
                i += 1;
                if i >= raw.len() {
                    return Err("--screenshot requires a file path".to_string());
                }
                screenshot = PathBuf::from(&raw[i]);
            }
            "--pak" => {
                i += 1;
                if i >= raw.len() {
                    return Err("--pak requires a file path".to_string());
                }
                pak_path = Some(PathBuf::from(&raw[i]));
            }
            other => {
                return Err(format!("Unknown argument: {other}"));
            }
        }
        i += 1;
    }

    let resolved_pak = pak_path.unwrap_or_else(default_pak_path);
    let selected = u8::from(want_auto) + u8::from(want_interactive) + u8::from(want_gen_pak);
    if selected > 1 {
        return Err(
            "Specify only one of --auto/--suite/--torture, --interactive, or --generate-pak"
                .to_string(),
        );
    }
    if want_interactive {
        Ok(CliMode::Interactive {
            pak_path: resolved_pak,
        })
    } else if want_gen_pak {
        Ok(CliMode::GeneratePak {
            pak_path: resolved_pak,
        })
    } else if want_auto {
        Ok(CliMode::Auto {
            out_json,
            screenshot,
            pak_path: resolved_pak,
            suite_filter,
            torture,
        })
    } else {
        Ok(CliMode::Help)
    }
}

pub fn print_help() {
    println!(
        "LayerBench v{LAYERBENCH_VERSION} - Standalone 64-bit 3D Conformance & Edge-Case Torture Workload"
    );
    println!();
    println!("USAGE:");
    println!(
        "  LayerBench.exe --auto [--suite <filter>] [--torture] [--out <report.json>] [--screenshot <frame.png>] [--pak <scene.pak>]"
    );
    println!("  LayerBench.exe --interactive [--pak <scene.pak>]");
    println!("  LayerBench.exe --generate-pak [--pak <scene.pak>]");
    println!("  LayerBench.exe --help | --version");
    println!();
    println!("SUITES (--suite filter matches ID substring or comma-separated list):");
    for id in platform::ALL_SUITE_IDS {
        println!("  - {id}");
    }
}

pub fn execute_cli(mode: CliMode) -> i32 {
    match mode {
        CliMode::Help => {
            print_help();
            0
        }
        CliMode::Version => {
            println!("LayerBench {LAYERBENCH_VERSION}");
            0
        }
        CliMode::GeneratePak { pak_path } => match write_deterministic_pak(&pak_path) {
            Ok((bytes, sha)) => {
                println!(
                    "Generated {} ({bytes} bytes, sha256={sha})",
                    pak_path.display()
                );
                0
            }
            Err(e) => {
                eprintln!("Error generating PAK: {e}");
                1
            }
        },
        CliMode::Interactive { pak_path } => match platform::run_interactive(&pak_path) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("Interactive mode error: {e}");
                1
            }
        },
        CliMode::Auto {
            out_json,
            screenshot,
            pak_path,
            suite_filter,
            torture,
        } => {
            let opts = RunOptions {
                suite_filter,
                torture,
            };
            run_auto(&out_json, &screenshot, &pak_path, &opts)
        }
    }
}

fn run_auto(out_json: &Path, screenshot: &Path, pak_path: &Path, opts: &RunOptions) -> i32 {
    let output = platform::run_all_suites(pak_path, screenshot, opts);
    let passed_suites = output.suites.iter().filter(|s| s.passed).count();
    let total_suites = output.suites.len();
    let passed_checks: usize = output
        .suites
        .iter()
        .map(|s| s.checks.iter().filter(|c| c.passed).count())
        .sum();
    let total_checks: usize = output.suites.iter().map(|s| s.checks.len()).sum();
    let all_passed = passed_suites == total_suites && passed_checks == total_checks;
    let total_ms: f64 = output.suites.iter().map(|s| s.duration_ms).sum();

    print_console_summary(
        &output,
        passed_suites,
        total_suites,
        passed_checks,
        total_checks,
        total_ms,
        out_json,
        opts,
    );

    let report_json = build_report_json(
        &output,
        passed_suites,
        total_suites,
        passed_checks,
        total_checks,
        all_passed,
        total_ms,
        opts,
    );
    if let Some(parent) = out_json.parent()
        && !parent.as_os_str().is_empty()
        && let Err(e) = fs::create_dir_all(parent)
    {
        eprintln!("Failed creating report directory {}: {e}", parent.display());
        return 1;
    }
    if let Err(e) = fs::write(out_json, report_json.to_pretty_string()) {
        eprintln!("Failed writing JSON report {}: {e}", out_json.display());
        return 1;
    }

    if all_passed { 0 } else { 1 }
}

#[allow(clippy::too_many_arguments)]
fn print_console_summary(
    out: &GauntletOutput,
    passed_suites: usize,
    total_suites: usize,
    passed_checks: usize,
    total_checks: usize,
    total_ms: f64,
    out_json: &Path,
    opts: &RunOptions,
) {
    let mode_tag = if opts.torture { "TORTURE" } else { "AUTO" };
    println!(
        "===================================================================================================="
    );
    println!(
        " LayerBench v{LAYERBENCH_VERSION} [{mode_tag}] | {}/{} | {} cores | GPU: {} | VRAM: {:.0}/{:.0} MiB",
        out.host.os,
        out.host.arch,
        out.host.logical_cores,
        out.host.gpu_adapter,
        out.host.vram_usage_mb,
        out.host.vram_budget_mb
    );
    println!(
        "===================================================================================================="
    );
    println!(
        " {:<30} | {:<6} | {:<7} | {:>9} | Details",
        "Suite ID", "Status", "Checks", "Time (ms)"
    );
    println!(
        "--------------------------------+--------+---------+-----------+------------------------------------"
    );
    for s in &out.suites {
        let status = if s.passed { "PASS" } else { "FAIL" };
        let c_pass = s.checks.iter().filter(|c| c.passed).count();
        let c_tot = s.checks.len();
        let c_str = format!("{c_pass}/{c_tot}");
        println!(
            " {:<30} | {:<6} | {:<7} | {:>9.2} | {}",
            s.id, status, c_str, s.duration_ms, s.summary
        );
    }
    println!(
        "----------------------------------------------------------------------------------------------------"
    );
    for s in &out.suites {
        println!(" [{}]", s.id);
        for c in &s.checks {
            let tag = if c.passed { "PASS" } else { "FAIL" };
            println!(
                "   [{tag}] {:<36} ({:>7.2} ms) - {}",
                c.id, c.duration_ms, c.metric
            );
        }
    }
    println!(
        "===================================================================================================="
    );
    println!(
        " RESULT: {passed_suites}/{total_suites} Suites PASS | {passed_checks}/{total_checks} Checks PASS | Total: {total_ms:.2} ms | Report: {}",
        out_json.display()
    );
    if !out.screenshot.path.is_empty() {
        println!(
            " FRAME : {} ({}x{}, SSIM={:.4}, SHA-256={})",
            out.screenshot.path,
            out.screenshot.width,
            out.screenshot.height,
            out.screenshot.ssim,
            out.screenshot.sha256
        );
    }
    println!(
        "===================================================================================================="
    );
}

#[allow(clippy::too_many_arguments)]
fn build_report_json(
    out: &GauntletOutput,
    passed_suites: usize,
    total_suites: usize,
    passed_checks: usize,
    total_checks: usize,
    all_passed: bool,
    total_ms: f64,
    opts: &RunOptions,
) -> JsonValue {
    let mut root = JsonValue::object();
    root.push_field("schema_version", JsonValue::from(2u32));
    root.push_field("layerbench_version", JsonValue::from(LAYERBENCH_VERSION));
    root.push_field("timestamp_utc", JsonValue::from(utc_timestamp_now()));
    root.push_field("torture_mode", JsonValue::from(opts.torture));
    root.push_field(
        "suite_filter",
        match &opts.suite_filter {
            Some(f) => JsonValue::from(f.clone()),
            None => JsonValue::Null,
        },
    );
    root.push_field("overall_pass", JsonValue::from(all_passed));
    root.push_field("passed_suites", JsonValue::from(passed_suites));
    root.push_field("total_suites", JsonValue::from(total_suites));
    root.push_field("passed_checks", JsonValue::from(passed_checks));
    root.push_field("total_checks", JsonValue::from(total_checks));
    root.push_field("total_duration_ms", JsonValue::from(total_ms));

    let mut host = JsonValue::object();
    host.push_field("os", JsonValue::from(out.host.os.clone()));
    host.push_field("arch", JsonValue::from(out.host.arch.clone()));
    host.push_field("logical_cores", JsonValue::from(out.host.logical_cores));
    host.push_field("page_size", JsonValue::from(out.host.page_size));
    host.push_field("gpu_adapter", JsonValue::from(out.host.gpu_adapter.clone()));
    host.push_field("gpu_vendor_id", JsonValue::from(out.host.gpu_vendor_id));
    host.push_field("gpu_device_id", JsonValue::from(out.host.gpu_device_id));
    host.push_field(
        "vram_dedicated_mb",
        JsonValue::from(out.host.vram_dedicated_mb),
    );
    host.push_field("vram_budget_mb", JsonValue::from(out.host.vram_budget_mb));
    host.push_field("vram_usage_mb", JsonValue::from(out.host.vram_usage_mb));
    root.push_field("host", host);

    let mut shot = JsonValue::object();
    shot.push_field("path", JsonValue::from(out.screenshot.path.clone()));
    shot.push_field("width", JsonValue::from(out.screenshot.width));
    shot.push_field("height", JsonValue::from(out.screenshot.height));
    shot.push_field("sha256", JsonValue::from(out.screenshot.sha256.clone()));
    shot.push_field("ssim", JsonValue::from(out.screenshot.ssim));
    root.push_field("screenshot", shot);

    let mut arr = Vec::with_capacity(out.suites.len());
    for s in &out.suites {
        let mut obj = JsonValue::object();
        let s_passed_checks = s.checks.iter().filter(|c| c.passed).count();
        obj.push_field("id", JsonValue::from(s.id));
        obj.push_field("name", JsonValue::from(s.name));
        obj.push_field(
            "status",
            JsonValue::from(if s.passed { "PASS" } else { "FAIL" }),
        );
        obj.push_field("passed", JsonValue::from(s.passed));
        obj.push_field("duration_ms", JsonValue::from(s.duration_ms));
        obj.push_field("passed_checks", JsonValue::from(s_passed_checks));
        obj.push_field("total_checks", JsonValue::from(s.checks.len()));
        obj.push_field("summary", JsonValue::from(s.summary.clone()));

        let mut check_arr = Vec::with_capacity(s.checks.len());
        for c in &s.checks {
            let mut cobj = JsonValue::object();
            cobj.push_field("id", JsonValue::from(c.id));
            cobj.push_field("name", JsonValue::from(c.name));
            cobj.push_field("passed", JsonValue::from(c.passed));
            cobj.push_field("duration_ms", JsonValue::from(c.duration_ms));
            cobj.push_field("metric", JsonValue::from(c.metric.clone()));
            check_arr.push(cobj);
        }
        obj.push_field("checks", JsonValue::Array(check_arr));
        obj.push_field("details", s.details.clone());
        arr.push(obj);
    }
    root.push_field("suites", JsonValue::Array(arr));
    root
}

fn utc_timestamp_now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format_unix_utc(secs)
}

fn format_unix_utc(unix_secs: u64) -> String {
    let days = (unix_secs / 86_400) as i64;
    let rem = unix_secs % 86_400;
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    let sec = rem % 60;

    // Howard Hinnant's civil-from-days algorithm
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };

    format!("{year:04}-{m:02}-{d:02}T{hour:02}:{min:02}:{sec:02}Z")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_parses_auto_suite_torture_and_interactive_flags() {
        let m1 = parse_args([
            "LayerBench.exe",
            "--auto",
            "--suite",
            "01,06",
            "--torture",
            "--out",
            "r.json",
            "--screenshot",
            "f.png",
        ])
        .unwrap();
        assert_eq!(
            m1,
            CliMode::Auto {
                out_json: PathBuf::from("r.json"),
                screenshot: PathBuf::from("f.png"),
                pak_path: default_pak_path(),
                suite_filter: Some("01,06".to_string()),
                torture: true,
            }
        );
        let m_suite_only = parse_args(["LayerBench.exe", "--suite", "audio"]).unwrap();
        assert!(matches!(
            m_suite_only,
            CliMode::Auto {
                suite_filter: Some(_),
                torture: false,
                ..
            }
        ));
        assert!(parse_args(["LayerBench.exe", "--suite", "does_not_exist"]).is_err());
        let m2 = parse_args(["LayerBench.exe", "--interactive"]).unwrap();
        assert!(matches!(m2, CliMode::Interactive { .. }));
        assert!(parse_args(["LayerBench.exe", "--auto", "--interactive"]).is_err());
    }

    #[test]
    fn unix_utc_epoch_formats_accurately() {
        assert_eq!(format_unix_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_unix_utc(1_700_000_000), "2023-11-14T22:13:20Z");
    }
}
