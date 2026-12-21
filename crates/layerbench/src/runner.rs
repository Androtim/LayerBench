//! CLI options parsing, gauntlet orchestration, JSON report generation, and console table printing.

use crate::json::JsonValue;
use crate::lab::{
    AdaptiveVramTarget, ComplexityLevel, FpsCapMode, LabSettings, ResolutionPreset,
    ResolutionTarget, RtMode, SoftShadowMode, UpscalerMode, WorkloadPreset,
};
use crate::pak::write_deterministic_pak;
use crate::platform::{self, GauntletOutput, RunOptions, validate_suite_filter};
use crate::traversal::{DEFAULT_TRAVERSAL_FRAMES_PER_PASS, TraversalConfig};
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
        opts: RunOptions,
    },
    Interactive {
        pak_path: PathBuf,
        settings: LabSettings,
    },
    Traversal {
        out_json: PathBuf,
        screenshot: Option<PathBuf>,
        config: TraversalConfig,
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

fn parse_bool_flag(flag: &str, val: &str) -> Result<bool, String> {
    match val.trim().to_ascii_lowercase().as_str() {
        "on" | "1" | "true" | "yes" => Ok(true),
        "off" | "0" | "false" | "no" => Ok(false),
        other => Err(format!(
            "Invalid {flag} value '{other}'. Expected: on or off"
        )),
    }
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
    let mut implied_auto = false;
    let mut want_interactive = false;
    let mut want_traversal = false;
    let mut want_gen_pak = false;
    let mut torture = false;
    let mut suite_filter: Option<String> = None;
    let mut out_json = PathBuf::from("reports").join("layerbench-report.json");
    let mut screenshot = PathBuf::from("reports").join("layerbench_frame.png");
    let mut explicit_screenshot = false;
    let mut capture_hud: Option<PathBuf> = None;
    let mut pak_path = None;
    let mut res_target = ResolutionTarget::default();
    let mut settings = LabSettings::default();
    let mut explicit_preset: Option<WorkloadPreset> = None;
    let mut explicit_vram_target: Option<AdaptiveVramTarget> = None;
    let mut explicit_rt: Option<RtMode> = None;
    let mut explicit_threads: Option<u32> = None;
    let mut explicit_lights: Option<u32> = None;
    let mut explicit_sharpness = false;
    let mut explicit_width: Option<u32> = None;
    let mut explicit_height: Option<u32> = None;
    let mut traversal_frames: usize = DEFAULT_TRAVERSAL_FRAMES_PER_PASS;
    let mut headless = false;

    let mut i = 1usize;
    while i < raw.len() {
        match raw[i].as_str() {
            "-h" | "--help" => return Ok(CliMode::Help),
            "-V" | "--version" => return Ok(CliMode::Version),
            "--auto" => want_auto = true,
            "--interactive" => want_interactive = true,
            "--traversal" => want_traversal = true,
            "--headless" | "--no-window" => headless = true,
            "--generate-pak" => want_gen_pak = true,
            "--torture" => {
                torture = true;
                want_auto = true;
            }
            "--auto-drs" => settings.auto_drs = true,
            "--suite" => {
                i += 1;
                let v = raw
                    .get(i)
                    .ok_or_else(|| "--suite requires a suite ID or substring filter".to_string())?;
                validate_suite_filter(v)?;
                suite_filter = Some(v.clone());
                want_auto = true;
            }
            "--out" | "--report" => {
                i += 1;
                let v = raw
                    .get(i)
                    .ok_or_else(|| "--out/--report requires a file path".to_string())?;
                out_json = PathBuf::from(v);
            }
            "--screenshot" => {
                i += 1;
                let v = raw
                    .get(i)
                    .ok_or_else(|| "--screenshot requires a file path".to_string())?;
                screenshot = PathBuf::from(v);
                explicit_screenshot = true;
            }
            "--width" => {
                i += 1;
                let v = raw
                    .get(i)
                    .ok_or_else(|| "--width requires a pixel width (64..7680)".to_string())?;
                let n: u32 = v
                    .parse()
                    .map_err(|_| format!("Invalid --width '{v}'. Expected 64..7680"))?;
                if !(64..=7680).contains(&n) {
                    return Err(format!("--width {n} out of range 64..7680"));
                }
                explicit_width = Some(n);
            }
            "--height" => {
                i += 1;
                let v = raw
                    .get(i)
                    .ok_or_else(|| "--height requires a pixel height (64..4320)".to_string())?;
                let n: u32 = v
                    .parse()
                    .map_err(|_| format!("Invalid --height '{v}'. Expected 64..4320"))?;
                if !(64..=4320).contains(&n) {
                    return Err(format!("--height {n} out of range 64..4320"));
                }
                explicit_height = Some(n);
            }
            "--frames" => {
                i += 1;
                let v = raw
                    .get(i)
                    .ok_or_else(|| "--frames requires a frame count (8..50000)".to_string())?;
                let n: usize = v
                    .parse()
                    .map_err(|_| format!("Invalid --frames '{v}'. Expected 8..50000"))?;
                if !(8..=50_000).contains(&n) {
                    return Err(format!("--frames {n} out of range 8..50000"));
                }
                traversal_frames = n;
            }
            "--capture-hud" => {
                i += 1;
                let v = raw
                    .get(i)
                    .ok_or_else(|| "--capture-hud requires a PNG path".to_string())?;
                capture_hud = Some(PathBuf::from(v));
            }
            "--pak" => {
                i += 1;
                let v = raw
                    .get(i)
                    .ok_or_else(|| "--pak requires a file path".to_string())?;
                pak_path = Some(PathBuf::from(v));
            }
            "--res" => {
                i += 1;
                let v = raw.get(i).ok_or_else(|| {
                    "--res requires 720p, 1080p, 1440p, 4k, or matrix".to_string()
                })?;
                res_target = ResolutionTarget::from_str_cli(v)?;
                if let ResolutionTarget::Single(preset) = res_target {
                    settings.resolution = preset;
                } else {
                    settings.resolution = ResolutionPreset::Res4k;
                }
            }
            "--upscaler" => {
                i += 1;
                let v = raw.get(i).ok_or_else(|| {
                    "--upscaler requires native|quality|balanced|performance".to_string()
                })?;
                settings.upscaler = UpscalerMode::from_str_cli(v)?;
                settings.drs_current_pct = settings.upscaler.scale_pct();
            }
            "--sharpness" => {
                i += 1;
                let v = raw
                    .get(i)
                    .ok_or_else(|| "--sharpness requires 0..100".to_string())?;
                let n: u32 = v
                    .parse()
                    .map_err(|_| format!("Invalid --sharpness '{v}'. Expected 0..100"))?;
                if n > 100 {
                    return Err(format!("--sharpness {n} out of range 0..100"));
                }
                settings.rcas_sharpness_pct = n;
                explicit_sharpness = true;
            }
            "--rt" => {
                i += 1;
                let v = raw
                    .get(i)
                    .ok_or_else(|| "--rt requires off|shadows|full".to_string())?;
                let mode = RtMode::from_str_cli(v)?;
                settings.rt_mode = mode;
                settings.rt_supported = mode != RtMode::Off;
                explicit_rt = Some(mode);
            }
            "--shadows" => {
                i += 1;
                let v = raw
                    .get(i)
                    .ok_or_else(|| "--shadows requires off|low|high".to_string())?;
                settings.soft_shadows = SoftShadowMode::from_str_cli(v)?;
            }
            "--ssao" => {
                i += 1;
                let v = raw
                    .get(i)
                    .ok_or_else(|| "--ssao requires on|off".to_string())?;
                settings.ssao = parse_bool_flag("--ssao", v)?;
            }
            "--ssr" => {
                i += 1;
                let v = raw
                    .get(i)
                    .ok_or_else(|| "--ssr requires on|off".to_string())?;
                settings.ssr = parse_bool_flag("--ssr", v)?;
            }
            "--fog" => {
                i += 1;
                let v = raw
                    .get(i)
                    .ok_or_else(|| "--fog requires on|off".to_string())?;
                settings.volumetric_fog = parse_bool_flag("--fog", v)?;
            }
            "--taa" => {
                i += 1;
                let v = raw
                    .get(i)
                    .ok_or_else(|| "--taa requires on|off".to_string())?;
                settings.taa = parse_bool_flag("--taa", v)?;
            }
            "--bloom" => {
                i += 1;
                let v = raw
                    .get(i)
                    .ok_or_else(|| "--bloom requires on|off".to_string())?;
                settings.bloom_aces = parse_bool_flag("--bloom", v)?;
            }
            "--complexity" => {
                i += 1;
                let v = raw
                    .get(i)
                    .ok_or_else(|| "--complexity requires 1|4|16|64".to_string())?;
                settings.complexity = ComplexityLevel::from_str_cli(v)?;
            }
            "--lights" => {
                i += 1;
                let v = raw
                    .get(i)
                    .ok_or_else(|| "--lights requires 0..64".to_string())?;
                let n: u32 = v
                    .parse()
                    .map_err(|_| format!("Invalid --lights '{v}'. Expected 0..64"))?;
                if n > 64 {
                    return Err(format!("--lights {n} out of range 0..64"));
                }
                settings.point_lights = n;
                explicit_lights = Some(n);
            }
            "--vram-mb" => {
                i += 1;
                let v = raw
                    .get(i)
                    .ok_or_else(|| "--vram-mb requires 0..4096".to_string())?;
                let n: u32 = v
                    .parse()
                    .map_err(|_| format!("Invalid --vram-mb '{v}'. Expected 0..4096"))?;
                if n > 4096 {
                    return Err(format!("--vram-mb {n} out of range 0..4096"));
                }
                settings.vram_pressure_mb = n;
            }
            "--threads" => {
                i += 1;
                let v = raw
                    .get(i)
                    .ok_or_else(|| "--threads requires a positive integer".to_string())?;
                let n: u32 = v.parse().map_err(|_| format!("Invalid --threads '{v}'"))?;
                if n == 0 || n > 256 {
                    return Err(format!("--threads {n} out of range 1..256"));
                }
                settings.cpu_workers = n;
                explicit_threads = Some(n);
            }
            "--preset" => {
                i += 1;
                let v = raw.get(i).ok_or_else(|| {
                    "--preset requires standard|heavy|extreme|traversal".to_string()
                })?;
                let preset = WorkloadPreset::from_str_cli(v)?;
                explicit_preset = Some(preset);
                if preset == WorkloadPreset::Traversal {
                    want_traversal = true;
                } else {
                    implied_auto = true;
                }
            }
            "--heavy" => {
                explicit_preset = Some(WorkloadPreset::Heavy);
                implied_auto = true;
            }
            "--vram-target" => {
                i += 1;
                let v = raw
                    .get(i)
                    .ok_or_else(|| "--vram-target requires off|50%|75%|80%|85%|92%".to_string())?;
                let target = AdaptiveVramTarget::from_str_cli(v)?;
                settings.vram_target = target;
                explicit_vram_target = Some(target);
            }
            "--audio-voices" => {
                i += 1;
                let v = raw
                    .get(i)
                    .ok_or_else(|| "--audio-voices requires 0..32".to_string())?;
                let n: u32 = v
                    .parse()
                    .map_err(|_| format!("Invalid --audio-voices '{v}'"))?;
                if n > 32 {
                    return Err(format!("--audio-voices {n} out of range 0..32"));
                }
                settings.audio_voices = n;
            }
            "--fps-cap" => {
                i += 1;
                let v = raw
                    .get(i)
                    .ok_or_else(|| "--fps-cap requires 0|30|60|120".to_string())?;
                settings.fps_cap = FpsCapMode::from_str_cli(v)?;
            }
            other => {
                return Err(format!("Unknown argument: {other}"));
            }
        }
        i += 1;
    }

    if !want_interactive && !want_gen_pak && implied_auto {
        want_auto = true;
    }

    if let Some(preset) = explicit_preset {
        if preset != WorkloadPreset::Standard {
            // Enable RT optimistically for Heavy/Extreme; GPU init clears rt_mode if hardware lacks DXR.
            settings.rt_supported = true;
        }
        settings.apply_workload_preset(preset);
        if let Some(vt) = explicit_vram_target {
            settings.vram_target = vt;
        }
        if let Some(rt) = explicit_rt {
            settings.rt_supported = rt != RtMode::Off;
            settings.rt_mode = rt;
        }
        if let Some(threads) = explicit_threads {
            settings.cpu_workers = threads;
        }
        if let Some(lights) = explicit_lights {
            settings.point_lights = lights;
        }
        settings.sanitize();
    }

    if want_interactive && want_traversal && explicit_preset == Some(WorkloadPreset::Traversal) {
        // Allow `--interactive --preset traversal` to open interactive mode
        want_traversal = false;
    }

    let resolved_pak = pak_path.unwrap_or_else(default_pak_path);
    let selected = u8::from(want_auto)
        + u8::from(want_interactive)
        + u8::from(want_traversal)
        + u8::from(want_gen_pak);
    if selected > 1 {
        return Err(
            "Specify only one of --auto/--suite/--torture, --traversal, --interactive, or --generate-pak"
                .to_string(),
        );
    }
    if want_traversal {
        let (def_w, def_h) = settings.resolution.dimensions();
        let width = explicit_width.unwrap_or(def_w);
        let height = explicit_height.unwrap_or(def_h);
        Ok(CliMode::Traversal {
            out_json,
            screenshot: explicit_screenshot.then_some(screenshot),
            config: TraversalConfig {
                width,
                height,
                frames_per_pass: traversal_frames,
                headless: true,
                save_screenshot: explicit_screenshot,
                ..TraversalConfig::default()
            },
        })
    } else if want_interactive {
        let _ = headless;
        Ok(CliMode::Interactive {
            pak_path: resolved_pak,
            settings,
        })
    } else if want_gen_pak {
        Ok(CliMode::GeneratePak {
            pak_path: resolved_pak,
        })
    } else if want_auto {
        let _ = (explicit_width, explicit_height, traversal_frames, headless);
        // In `--auto` standard matrix/baseline mode without explicit lights/sharpness, default to reference-exact clean scene
        if explicit_lights.is_none() && settings.workload_preset == WorkloadPreset::Standard {
            settings.point_lights = 0;
        }
        if !explicit_sharpness {
            settings.rcas_sharpness_pct = 0;
        }
        Ok(CliMode::Auto {
            out_json,
            screenshot,
            pak_path: resolved_pak,
            opts: RunOptions {
                suite_filter,
                torture,
                res_target,
                settings,
                capture_hud,
            },
        })
    } else {
        Ok(CliMode::Help)
    }
}

pub fn print_help() {
    println!(
        "LayerBench v{LAYERBENCH_VERSION} - Dynamic Hardware-Adaptive 3D Conformance, Multi-Res Matrix & Heavyweight Stress Lab"
    );
    println!();
    println!("USAGE:");
    println!(
        "  LayerBench.exe --auto [--preset standard|heavy|extreme] [--heavy] [--vram-target off|50%|75%|85%|92%]"
    );
    println!(
        "                        [--res 720p|1080p|1440p|4k|matrix] [--suite <filter>] [--torture]"
    );
    println!(
        "                        [--out|--report <report.json>] [--screenshot <frame.png>] [--capture-hud <hud.png>]"
    );
    println!(
        "  LayerBench.exe --traversal [--preset traversal] [--width <px>] [--height <px>] [--frames <N>]"
    );
    println!(
        "                             [--res 720p|1080p|1440p|4k] [--report|--out <report.json>] [--headless|--no-window]"
    );
    println!("                             [--screenshot <frame.png>]");
    println!(
        "  LayerBench.exe --interactive [--preset standard|heavy|extreme|traversal] [--res 720p|1080p|1440p|4k] [stress flags...]"
    );
    println!("  LayerBench.exe --generate-pak [--pak <scene.pak>]");
    println!("  LayerBench.exe --help | --version");
    println!();
    println!("STRESS & RENDER FLAGS (for --auto, --traversal, and --interactive):");
    println!(
        "  --preset <standard|heavy|extreme|traversal>  Workload preset (--heavy = heavy @ 80% VRAM, --traversal = streaming stutter)"
    );
    println!(
        "  --width <64..7680> --height <64..4320>       Explicit render dimensions for --traversal"
    );
    println!(
        "  --frames <8..50000>                          Frames per cold/warm pass in --traversal (default: 120)"
    );
    println!("  --report <path>                              Alias for --out <report.json>");
    println!(
        "  --headless | --no-window                     Run offscreen without opening a window"
    );
    println!(
        "  --vram-target <off|50%|75%|80%|85%|92%> Closed-loop adaptive VRAM streaming target (% of live budget)"
    );
    println!("  --res <720p|1080p|1440p|4k|matrix>      Output resolution or full matrix");
    println!(
        "  --upscaler <native|quality|balanced|performance> [--auto-drs] [--sharpness 0..100]"
    );
    println!("  --rt <off|shadows|full>                 GPU ray-traced shadows & reflections");
    println!(
        "  --shadows <off|low|high> --ssao <on|off> --ssr <on|off> --fog <on|off> --taa <on|off> --bloom <on|off>"
    );
    println!("  --complexity <1|4|16|64>                Orbiting cluster multiplier");
    println!("  --lights <0..64>                        Dynamic point lights");
    println!("  --vram-mb <0..4096>                     Fixed VRAM pressure injector (MiB)");
    println!("  --threads <N> --audio-voices <0..32> --fps-cap <0|30|60|120>");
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
        CliMode::Interactive { pak_path, settings } => {
            match platform::run_interactive(&pak_path, &settings) {
                Ok(()) => 0,
                Err(e) => {
                    eprintln!("Interactive mode error: {e}");
                    1
                }
            }
        }
        CliMode::Traversal {
            out_json,
            screenshot,
            config,
        } => run_traversal(&out_json, screenshot.as_deref(), &config),
        CliMode::Auto {
            out_json,
            screenshot,
            pak_path,
            opts,
        } => run_auto(&out_json, &screenshot, &pak_path, &opts),
    }
}

fn run_traversal(out_json: &Path, screenshot: Option<&Path>, config: &TraversalConfig) -> i32 {
    let report = platform::run_traversal(config, screenshot);
    report.print_summary(LAYERBENCH_VERSION, out_json);

    let report_json = report.to_json(LAYERBENCH_VERSION, &utc_timestamp_now());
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
    if report.passed { 0 } else { 1 }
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
    let mode_tag = if opts.torture {
        "TORTURE".to_string()
    } else if opts.settings.workload_preset != WorkloadPreset::Standard {
        format!("AUTO+{}", opts.settings.workload_preset.label())
    } else if opts.res_target == ResolutionTarget::Matrix {
        "AUTO+MATRIX".to_string()
    } else {
        "AUTO".to_string()
    };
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
    if !out.matrix.is_empty() {
        println!(" [Resolution Matrix]");
        println!(
            "   {:<6} | {:<10} | {:<5} | {:>7} | {:>6} | {:>7} | {:>7} | {:>6} | {:>6} | {:>6} | {:>3} | {:>6} | {:>6}",
            "Preset",
            "Resolution",
            "RT",
            "Avg FPS",
            "1%Low",
            "0.1%Low",
            "0.01%L",
            "Max ms",
            ">16.7%",
            ">33.3%",
            "H33",
            "GPU ms",
            "SSIM"
        );
        for m in &out.matrix {
            println!(
                "   {:<6} | {:<10} | {:<5} | {:>7.1} | {:>6.1} | {:>7.1} | {:>7.1} | {:>6.2} | {:>5.1}% | {:>5.1}% | {:>3} | {:>6.2} | {:>6.4}",
                m.preset,
                m.resolution,
                m.rt_mode,
                m.avg_fps,
                m.one_percent_low_fps,
                m.point_one_percent_low_fps,
                m.low_0_01pct_fps,
                m.max_frame_ms,
                m.pct_over_16_67ms,
                m.pct_over_33_33ms,
                m.hitch_count_33ms,
                m.gpu_ms,
                m.ssim
            );
        }
        println!(
            "----------------------------------------------------------------------------------------------------"
        );
    }
    for s in &out.suites {
        println!(" [{}]", s.id);
        for c in &s.checks {
            let tag = if c.passed { "PASS" } else { "FAIL" };
            println!(
                "   [{tag}] {:<38} ({:>7.2} ms) - {}",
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
    if let Some(ref hud_p) = opts.capture_hud {
        println!(
            " HUD   : {} (1920x1080 Live HUD + Stress Lab)",
            hud_p.display()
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
    root.push_field("schema_version", JsonValue::from(4u32));
    root.push_field("layerbench_version", JsonValue::from(LAYERBENCH_VERSION));
    root.push_field("timestamp_utc", JsonValue::from(utc_timestamp_now()));
    root.push_field("torture_mode", JsonValue::from(opts.torture));
    root.push_field("res_target", JsonValue::from(opts.res_target.cli_name()));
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

    let mut cfg = JsonValue::object();
    cfg.push_field(
        "workload_preset",
        JsonValue::from(opts.settings.workload_preset.cli_name()),
    );
    cfg.push_field(
        "vram_target",
        JsonValue::from(opts.settings.vram_target.cli_name()),
    );
    cfg.push_field(
        "resolution",
        JsonValue::from(opts.settings.resolution.cli_name()),
    );
    cfg.push_field(
        "upscaler",
        JsonValue::from(opts.settings.upscaler.cli_name()),
    );
    cfg.push_field("auto_drs", JsonValue::from(opts.settings.auto_drs));
    cfg.push_field(
        "sharpness_pct",
        JsonValue::from(opts.settings.rcas_sharpness_pct),
    );
    cfg.push_field("rt_mode", JsonValue::from(opts.settings.rt_mode.cli_name()));
    cfg.push_field(
        "soft_shadows",
        JsonValue::from(opts.settings.soft_shadows.label()),
    );
    cfg.push_field("ssao", JsonValue::from(opts.settings.ssao));
    cfg.push_field("ssr", JsonValue::from(opts.settings.ssr));
    cfg.push_field(
        "volumetric_fog",
        JsonValue::from(opts.settings.volumetric_fog),
    );
    cfg.push_field("taa", JsonValue::from(opts.settings.taa));
    cfg.push_field("bloom_aces", JsonValue::from(opts.settings.bloom_aces));
    cfg.push_field(
        "complexity",
        JsonValue::from(opts.settings.complexity.multiplier()),
    );
    cfg.push_field("point_lights", JsonValue::from(opts.settings.point_lights));
    cfg.push_field(
        "fps_cap",
        JsonValue::from(opts.settings.fps_cap.target_fps()),
    );
    cfg.push_field(
        "vram_pressure_mb",
        JsonValue::from(opts.settings.vram_pressure_mb),
    );
    cfg.push_field("cpu_workers", JsonValue::from(opts.settings.cpu_workers));
    cfg.push_field("audio_voices", JsonValue::from(opts.settings.audio_voices));
    root.push_field("settings", cfg);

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
    host.push_field("rt_supported", JsonValue::from(out.host.rt_supported));
    host.push_field("rt_tier", JsonValue::from(out.host.rt_tier));
    root.push_field("host", host);

    let mut shot = JsonValue::object();
    shot.push_field("path", JsonValue::from(out.screenshot.path.clone()));
    shot.push_field("width", JsonValue::from(out.screenshot.width));
    shot.push_field("height", JsonValue::from(out.screenshot.height));
    shot.push_field("sha256", JsonValue::from(out.screenshot.sha256.clone()));
    shot.push_field("ssim", JsonValue::from(out.screenshot.ssim));
    root.push_field("screenshot", shot);

    let mut mat_arr = Vec::with_capacity(out.matrix.len());
    for m in &out.matrix {
        let mut mo = JsonValue::object();
        mo.push_field("preset", JsonValue::from(m.preset));
        mo.push_field("resolution", JsonValue::from(m.resolution.clone()));
        mo.push_field("width", JsonValue::from(m.width));
        mo.push_field("height", JsonValue::from(m.height));
        mo.push_field("rt_mode", JsonValue::from(m.rt_mode));
        mo.push_field("upscaler", JsonValue::from(m.upscaler));
        mo.push_field("avg_fps", JsonValue::from(m.avg_fps));
        mo.push_field(
            "one_percent_low_fps",
            JsonValue::from(m.one_percent_low_fps),
        );
        mo.push_field("low_1pct_fps", JsonValue::from(m.one_percent_low_fps));
        mo.push_field("p99_ms", JsonValue::from(m.p99_ms));
        mo.push_field(
            "point_one_percent_low_fps",
            JsonValue::from(m.point_one_percent_low_fps),
        );
        mo.push_field(
            "low_0_1pct_fps",
            JsonValue::from(m.point_one_percent_low_fps),
        );
        mo.push_field("p999_ms", JsonValue::from(m.p999_ms));
        mo.push_field("low_0_01pct_fps", JsonValue::from(m.low_0_01pct_fps));
        mo.push_field("p9999_ms", JsonValue::from(m.p9999_ms));
        mo.push_field("pct_over_16_67ms", JsonValue::from(m.pct_over_16_67ms));
        mo.push_field("pct_over_33_33ms", JsonValue::from(m.pct_over_33_33ms));
        mo.push_field("hitch_count_33ms", JsonValue::from(m.hitch_count_33ms));
        mo.push_field("max_frame_ms", JsonValue::from(m.max_frame_ms));
        mo.push_field("gpu_ms", JsonValue::from(m.gpu_ms));
        mo.push_field("vram_used_mb", JsonValue::from(m.vram_used_mb));
        mo.push_field("vram_budget_mb", JsonValue::from(m.vram_budget_mb));
        mo.push_field(
            "triangles_per_frame",
            JsonValue::from(m.triangles_per_frame),
        );
        mo.push_field("indirect_batches", JsonValue::from(m.indirect_batches));
        mo.push_field("ssim", JsonValue::from(m.ssim));
        mat_arr.push(mo);
    }
    root.push_field("resolution_matrix", JsonValue::Array(mat_arr));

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
        assert!(matches!(
            m1,
            CliMode::Auto {
                opts: RunOptions {
                    suite_filter: Some(_),
                    torture: true,
                    ..
                },
                ..
            }
        ));
        let m_suite_only = parse_args(["LayerBench.exe", "--suite", "audio"]).unwrap();
        assert!(matches!(
            m_suite_only,
            CliMode::Auto {
                opts: RunOptions {
                    suite_filter: Some(_),
                    torture: false,
                    ..
                },
                ..
            }
        ));
        assert!(parse_args(["LayerBench.exe", "--suite", "does_not_exist"]).is_err());
        let m2 = parse_args(["LayerBench.exe", "--interactive"]).unwrap();
        assert!(matches!(m2, CliMode::Interactive { .. }));
        assert!(parse_args(["LayerBench.exe", "--auto", "--interactive"]).is_err());
    }

    #[test]
    fn cli_parses_all_v030_stress_and_matrix_flags() {
        let m = parse_args([
            "LayerBench.exe",
            "--auto",
            "--res",
            "matrix",
            "--upscaler",
            "quality",
            "--auto-drs",
            "--sharpness",
            "75",
            "--rt",
            "full",
            "--shadows",
            "low",
            "--ssao",
            "on",
            "--ssr",
            "on",
            "--fog",
            "on",
            "--taa",
            "on",
            "--bloom",
            "off",
            "--complexity",
            "16",
            "--lights",
            "32",
            "--vram-mb",
            "1024",
            "--threads",
            "8",
            "--audio-voices",
            "16",
            "--fps-cap",
            "120",
            "--capture-hud",
            "reports/hud.png",
        ])
        .unwrap();
        match m {
            CliMode::Auto { opts, .. } => {
                assert_eq!(opts.res_target, ResolutionTarget::Matrix);
                assert_eq!(opts.settings.upscaler, UpscalerMode::Quality);
                assert!(opts.settings.auto_drs);
                assert_eq!(opts.settings.rcas_sharpness_pct, 75);
                assert_eq!(opts.settings.rt_mode, RtMode::ShadowsAndReflections);
                assert_eq!(opts.settings.soft_shadows, SoftShadowMode::Low);
                assert!(opts.settings.ssao);
                assert!(opts.settings.ssr);
                assert!(opts.settings.volumetric_fog);
                assert!(opts.settings.taa);
                assert!(!opts.settings.bloom_aces);
                assert_eq!(opts.settings.complexity, ComplexityLevel::X16);
                assert_eq!(opts.settings.point_lights, 32);
                assert_eq!(opts.settings.vram_pressure_mb, 1024);
                assert_eq!(opts.settings.cpu_workers, 8);
                assert_eq!(opts.settings.audio_voices, 16);
                assert_eq!(opts.settings.fps_cap, FpsCapMode::Fps120);
                assert_eq!(opts.capture_hud, Some(PathBuf::from("reports/hud.png")));
            }
            _ => panic!("Expected Auto mode"),
        }
    }

    #[test]
    fn cli_parses_v040_heavy_extreme_and_vram_target_flags() {
        let m_heavy = parse_args(["LayerBench.exe", "--heavy", "--res", "1080p"]).unwrap();
        match m_heavy {
            CliMode::Auto { opts, .. } => {
                assert_eq!(opts.settings.workload_preset, WorkloadPreset::Heavy);
                assert_eq!(opts.settings.vram_target, AdaptiveVramTarget::Pct(80));
                assert_eq!(opts.settings.resolution, ResolutionPreset::Res1080p);
                assert_eq!(opts.settings.point_lights, 32);
                assert!(opts.settings.ssao && opts.settings.ssr && opts.settings.volumetric_fog);
            }
            _ => panic!("Expected Auto mode"),
        }

        let m_extreme = parse_args([
            "LayerBench.exe",
            "--vram-target",
            "92%",
            "--preset",
            "extreme",
            "--res",
            "4k",
        ])
        .unwrap();
        match m_extreme {
            CliMode::Auto { opts, .. } => {
                assert_eq!(opts.settings.workload_preset, WorkloadPreset::Extreme);
                assert_eq!(opts.settings.vram_target, AdaptiveVramTarget::Pct(92));
                assert_eq!(opts.settings.resolution, ResolutionPreset::Res4k);
                assert_eq!(opts.settings.point_lights, 64);
            }
            _ => panic!("Expected Auto mode"),
        }

        let m_interactive_heavy = parse_args([
            "LayerBench.exe",
            "--interactive",
            "--heavy",
            "--vram-target",
            "off",
        ])
        .unwrap();
        match m_interactive_heavy {
            CliMode::Interactive { settings, .. } => {
                assert_eq!(settings.workload_preset, WorkloadPreset::Heavy);
                assert_eq!(settings.vram_target, AdaptiveVramTarget::Off);
            }
            _ => panic!("Expected Interactive mode"),
        }
    }

    #[test]
    fn cli_parses_traversal_flags_and_aliases() {
        let m1 = parse_args([
            "LayerBench.exe",
            "--traversal",
            "--width",
            "1920",
            "--height",
            "1080",
            "--frames",
            "240",
            "--report",
            "reports/traversal.json",
            "--headless",
            "--screenshot",
            "reports/trav.png",
        ])
        .unwrap();
        match m1 {
            CliMode::Traversal {
                out_json,
                screenshot,
                config,
            } => {
                assert_eq!(out_json, PathBuf::from("reports/traversal.json"));
                assert_eq!(screenshot, Some(PathBuf::from("reports/trav.png")));
                assert_eq!(config.width, 1920);
                assert_eq!(config.height, 1080);
                assert_eq!(config.frames_per_pass, 240);
                assert!(config.headless);
                assert!(config.save_screenshot);
            }
            _ => panic!("Expected Traversal mode"),
        }

        let m2 = parse_args([
            "LayerBench.exe",
            "--preset",
            "traversal",
            "--res",
            "1440p",
            "--no-window",
            "--out",
            "out.json",
        ])
        .unwrap();
        match m2 {
            CliMode::Traversal {
                out_json,
                screenshot,
                config,
            } => {
                assert_eq!(out_json, PathBuf::from("out.json"));
                assert!(screenshot.is_none());
                assert_eq!(config.width, 2560);
                assert_eq!(config.height, 1440);
                assert_eq!(config.frames_per_pass, DEFAULT_TRAVERSAL_FRAMES_PER_PASS);
                assert!(config.headless);
            }
            _ => panic!("Expected Traversal mode from --preset traversal"),
        }

        let m_interactive =
            parse_args(["LayerBench.exe", "--interactive", "--preset", "traversal"]).unwrap();
        match m_interactive {
            CliMode::Interactive { settings, .. } => {
                assert_eq!(settings.workload_preset, WorkloadPreset::Traversal);
            }
            _ => panic!("Expected Interactive mode with traversal preset"),
        }

        assert!(parse_args(["LayerBench.exe", "--auto", "--traversal"]).is_err());
        assert!(parse_args(["LayerBench.exe", "--traversal", "--frames", "2"]).is_err());
        assert!(parse_args(["LayerBench.exe", "--traversal", "--width", "16"]).is_err());
    }

    #[test]
    fn unix_utc_epoch_formats_accurately() {
        assert_eq!(format_unix_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_unix_utc(1_700_000_000), "2023-11-14T22:13:20Z");
    }
}
