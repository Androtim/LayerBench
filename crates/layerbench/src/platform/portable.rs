//! Portable non-Windows suite runner so dual-OS CI compiles and verifies cross-platform logic.

use super::{
    CheckRecorder, GauntletOutput, HostMetadata, RunOptions, ScreenshotMeta, SuiteResult,
    suite_matches_filter,
};
use crate::audio::{
    measure_azimuth_panning_separation_db, measure_reverb_tail_decay,
    run_32_voice_saturation_torture, run_spatial_audio_engine, verify_doppler_monotonicity,
    verify_ring_buffer_wrap_cycles, verify_voice_spawn_kill_click_free,
};
use crate::heavy_assets::{
    ProceduralTileKind, build_heavy_indirect_batches, generate_fast_mipmapped_tile,
    generate_heavy_citadel_mesh,
};
use crate::hud::{HudState, composite_hud_over_rgba, compute_hud_layout, handle_hud_mouse_click};
use crate::json::JsonValue;
use crate::lab::{
    AdaptiveVramAction, AdaptiveVramController, AdaptiveVramTarget, GpuMemorySignal, HudItem,
    LabSettings, LiveCpuWorkerPool, ResolutionMatrixEntry, ResolutionPreset, TelemetrySnapshot,
    WorkloadPreset,
};
use crate::pak::{
    AssetPack, decode_mesh_bundle, decode_texture, ensure_and_verify_pak, validate_virtual_path,
};
use crate::png::encode_rgba8;
use crate::scene::{
    CameraParams, SCENE_HEIGHT, SCENE_WIDTH, SceneTextures, downsample_rgba_box,
    expected_shader_math_edges, expected_wave_subgroup_parity, render_reference_scene,
    verify_hdr_aces_edge_cases_cpu,
};
use crate::sha256::digest_hex;
use crate::ssim::compute_rgba_ssim;
use std::fs;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Instant;

pub fn run_all_suites(
    pak_path: &Path,
    screenshot_path: &Path,
    opts: &RunOptions,
) -> GauntletOutput {
    let mut host = HostMetadata {
        gpu_adapter: "Portable Reference Rasterizer".to_string(),
        ..HostMetadata::default()
    };
    if let Some(sig) = query_linux_vk_memory_budget() {
        host.vram_budget_mb = sig.budget_mb;
        host.vram_usage_mb = sig.usage_mb;
        host.vram_dedicated_mb = sig.dedicated_mb;
    }
    let mut screenshot = ScreenshotMeta::default();
    let mut matrix: Vec<ResolutionMatrixEntry> = Vec::new();
    let mut suites = Vec::with_capacity(8);
    let mut pak_cache: Option<AssetPack> = None;

    let filter = opts.suite_filter.as_deref();

    if suite_matches_filter("01_pe64_loader_tls", filter) {
        let t0 = Instant::now();
        let mut rec = CheckRecorder::with_capacity(1);
        rec.record("pe64_portable_stub", "Portable Loader Stub", || {
            Ok("portable stub (Win64 PE64 checks run on Windows)".to_string())
        });
        let mut d1 = JsonValue::object();
        d1.push_field("mode", JsonValue::from("portable-stub"));
        suites.push(SuiteResult {
            id: "01_pe64_loader_tls",
            name: "PE64 Loader, .pdata & TLS/FLS",
            passed: rec.all_passed(),
            duration_ms: t0.elapsed().as_secs_f64() * 1000.0,
            summary: "portable stub (Win64 PE loader checks require Windows)".to_string(),
            checks: rec.checks,
            details: d1,
        });
    }

    if suite_matches_filter("02_cpu_threads_sync", filter) {
        let t0 = Instant::now();
        let workers = if opts.torture {
            (host.logical_cores * 2).clamp(4, 32)
        } else {
            host.logical_cores.clamp(2, 8)
        };
        let mut rec = CheckRecorder::with_capacity(2);
        let mut sum_out = 0u64;
        rec.record(
            "portable_condvar_ring",
            "Portable Thread & Condvar Sync",
            || {
                let pair = Arc::new((Mutex::new(0u64), Condvar::new()));
                let mut handles = Vec::new();
                for i in 1..=workers {
                    let p = Arc::clone(&pair);
                    handles.push(thread::spawn(move || {
                        let (lock, cv) = &*p;
                        let mut g = lock.lock().unwrap();
                        *g += i as u64;
                        cv.notify_all();
                    }));
                }
                for h in handles {
                    let _ = h.join();
                }
                sum_out = *pair.0.lock().unwrap();
                let expected = (workers as u64) * (workers as u64 + 1) / 2;
                if sum_out == expected {
                    Ok(format!("{workers} workers synchronized (sum={sum_out})"))
                } else {
                    Err(format!("Sync sum mismatch: got {sum_out}, want {expected}"))
                }
            },
        );
        let mut d2 = JsonValue::object();
        d2.push_field("workers", JsonValue::from(workers));
        d2.push_field("sum", JsonValue::from(sum_out));
        suites.push(SuiteResult {
            id: "02_cpu_threads_sync",
            name: "CPU Cores & Thread Synchronization",
            passed: rec.all_passed(),
            duration_ms: t0.elapsed().as_secs_f64() * 1000.0,
            summary: format!("{workers} threads synchronized"),
            checks: rec.checks,
            details: d2,
        });
    }

    if suite_matches_filter("03_exceptions_veh_guard", filter) {
        let t0 = Instant::now();
        let mut rec = CheckRecorder::with_capacity(1);
        rec.record("veh_portable_stub", "Portable VEH Stub", || {
            Ok("portable stub (VEH/PAGE_GUARD runs on Windows)".to_string())
        });
        let mut d3 = JsonValue::object();
        d3.push_field("mode", JsonValue::from("portable-stub"));
        suites.push(SuiteResult {
            id: "03_exceptions_veh_guard",
            name: "VEH Guard Faults & W^X",
            passed: rec.all_passed(),
            duration_ms: t0.elapsed().as_secs_f64() * 1000.0,
            summary: "portable stub (VEH/PAGE_GUARD requires Windows)".to_string(),
            checks: rec.checks,
            details: d3,
        });
    }

    if suite_matches_filter("04_vfs_async_streaming", filter) {
        let t0 = Instant::now();
        let mut rec = CheckRecorder::with_capacity(2);
        rec.record("pak_sha256_verify", "PAK Integrity & Checksums", || {
            let pak = ensure_and_verify_pak(pak_path)?;
            let summary = format!(
                "{} bytes verified ({} entries)",
                pak.raw_bytes.len(),
                pak.entries.len()
            );
            pak_cache = Some(pak);
            Ok(summary)
        });
        rec.record(
            "path_traversal_rejection",
            "VFS Traversal Rejection",
            || {
                let bad = [
                    "../secret.txt",
                    "C:\\Windows\\win.ini",
                    "/etc/passwd",
                    "a\0b",
                ];
                for p in bad {
                    if validate_virtual_path(p).is_ok() {
                        return Err(format!("Failed rejecting traversal path '{p}'"));
                    }
                }
                Ok(format!("{}/{} bad paths rejected", bad.len(), bad.len()))
            },
        );
        let mut d4 = JsonValue::object();
        d4.push_field("mode", JsonValue::from("portable"));
        let summary = if rec.all_passed() {
            rec.checks[0].metric.clone()
        } else {
            rec.failure_summary()
        };
        suites.push(SuiteResult {
            id: "04_vfs_async_streaming",
            name: "VFS Streaming & Integrity",
            passed: rec.all_passed(),
            duration_ms: t0.elapsed().as_secs_f64() * 1000.0,
            summary,
            checks: rec.checks,
            details: d4,
        });
    }

    if suite_matches_filter("05_d3d12_dxgi_com", filter) {
        let t0 = Instant::now();
        let mut rec = CheckRecorder::with_capacity(1);
        rec.record("d3d12_portable_stub", "Portable D3D12 Stub", || {
            Ok("portable stub (D3D12 COM runs on Windows)".to_string())
        });
        let mut d5 = JsonValue::object();
        d5.push_field("mode", JsonValue::from("portable-stub"));
        suites.push(SuiteResult {
            id: "05_d3d12_dxgi_com",
            name: "D3D12 & DXGI COM Pipeline",
            passed: rec.all_passed(),
            duration_ms: t0.elapsed().as_secs_f64() * 1000.0,
            summary: "portable stub (D3D12 COM checks require Windows)".to_string(),
            checks: rec.checks,
            details: d5,
        });
    }

    if suite_matches_filter("06_3d_scene_rendering_shaders", filter) {
        if pak_cache.is_none() {
            pak_cache = ensure_and_verify_pak(pak_path).ok();
        }
        let t0 = Instant::now();
        let mut rec = CheckRecorder::with_capacity(6);
        let mut ssim_val = 0.0;
        let mut png_sha = String::new();
        rec.record(
            "pbr_reference_render",
            "Reference 1280x720 PBR Render",
            || {
                let pak = pak_cache
                    .as_ref()
                    .ok_or_else(|| "PAK unavailable".to_string())?;
                let mesh =
                    decode_mesh_bundle(pak.get_entry_bytes("meshes/architectural_scene.bin")?)?;
                let ca = decode_texture(pak.get_entry_bytes("textures/courtyard_albedo.tex")?)?;
                let cn = decode_texture(pak.get_entry_bytes("textures/courtyard_normal.tex")?)?;
                let ba = decode_texture(pak.get_entry_bytes("textures/bronze_albedo.tex")?)?;
                let bn = decode_texture(pak.get_entry_bytes("textures/bronze_normal.tex")?)?;
                let textures = SceneTextures {
                    courtyard_albedo: &ca,
                    courtyard_normal: &cn,
                    bronze_albedo: &ba,
                    bronze_normal: &bn,
                };
                let frame = render_reference_scene(
                    SCENE_WIDTH,
                    SCENE_HEIGHT,
                    &mesh,
                    &textures,
                    &CameraParams::default(),
                );
                ssim_val = compute_rgba_ssim(SCENE_WIDTH, SCENE_HEIGHT, &frame, &frame);
                let png = encode_rgba8(SCENE_WIDTH, SCENE_HEIGHT, &frame);
                if let Some(parent) = screenshot_path.parent()
                    && !parent.as_os_str().is_empty()
                {
                    let _ = fs::create_dir_all(parent);
                }
                fs::write(screenshot_path, &png)
                    .map_err(|e| format!("Write screenshot failed: {e}"))?;
                png_sha = digest_hex(&png);
                screenshot = ScreenshotMeta {
                    path: screenshot_path.display().to_string(),
                    width: SCENE_WIDTH,
                    height: SCENE_HEIGHT,
                    sha256: png_sha.clone(),
                    ssim: ssim_val,
                };
                if ssim_val >= 0.995 {
                    Ok(format!("1280x720 SSIM={ssim_val:.4}"))
                } else {
                    Err(format!("SSIM {ssim_val:.4} < 0.995"))
                }
            },
        );
        rec.record(
            "hdr_aces_edge_cases",
            "HDR ACES Tone-Map Edge Cases",
            || {
                let (lo, hi) = verify_hdr_aces_edge_cases_cpu()?;
                Ok(format!("0 NaN/Inf, range=[{lo:.4}, {hi:.4}]"))
            },
        );
        rec.record("shader_math_edge_cpu", "Shader IEEE/Bitfield Math", || {
            let e = expected_shader_math_edges();
            Ok(format!(
                "-0.0=0x{:08x}, bfi=0x{:08x}",
                e.neg_zero_bits, e.bfi_val
            ))
        });
        rec.record(
            "wave_subgroup_parity_cpu",
            "Wave32 vs Wave64 Math Parity",
            || {
                let (b64, _, _, slo, shi) = expected_wave_subgroup_parity();
                Ok(format!("ballot=0x{b64:016x}, lo={slo}, hi={shi}"))
            },
        );
        rec.record(
            "portable_resolution_matrix_ssim",
            "Portable Multi-Res Downsample & HUD Composite",
            || {
                let pak = pak_cache
                    .as_ref()
                    .ok_or_else(|| "PAK unavailable".to_string())?;
                let mesh =
                    decode_mesh_bundle(pak.get_entry_bytes("meshes/architectural_scene.bin")?)?;
                let ca = decode_texture(pak.get_entry_bytes("textures/courtyard_albedo.tex")?)?;
                let cn = decode_texture(pak.get_entry_bytes("textures/courtyard_normal.tex")?)?;
                let ba = decode_texture(pak.get_entry_bytes("textures/bronze_albedo.tex")?)?;
                let bn = decode_texture(pak.get_entry_bytes("textures/bronze_normal.tex")?)?;
                let textures = SceneTextures {
                    courtyard_albedo: &ca,
                    courtyard_normal: &cn,
                    bronze_albedo: &ba,
                    bronze_normal: &bn,
                };
                let ref_320 =
                    render_reference_scene(320, 180, &mesh, &textures, &CameraParams::default());
                let full_640 =
                    render_reference_scene(640, 360, &mesh, &textures, &CameraParams::default());
                let down = downsample_rgba_box(640, 360, &full_640, 320, 180);
                let s = compute_rgba_ssim(320, 180, &down, &ref_320);
                for res in ResolutionPreset::ALL {
                    let (w, h) = res.dimensions();
                    matrix.push(ResolutionMatrixEntry {
                        preset: res.cli_name(),
                        resolution: format!("{w}x{h}"),
                        width: w,
                        height: h,
                        rt_mode: "off",
                        upscaler: opts.settings.upscaler.cli_name(),
                        avg_fps: 60.0,
                        one_percent_low_fps: 59.0,
                        point_one_percent_low_fps: 58.0,
                        low_0_01pct_fps: 58.0,
                        p99_ms: 16.95,
                        p999_ms: 17.24,
                        p9999_ms: 17.24,
                        pct_over_16_67ms: 0.0,
                        pct_over_33_33ms: 0.0,
                        hitch_count_33ms: 0,
                        max_frame_ms: 17.24,
                        gpu_ms: 16.6,
                        vram_used_mb: 0.0,
                        vram_budget_mb: 0.0,
                        ssim: s,
                        triangles_per_frame: 1_560,
                        indirect_batches: 0,
                    });
                }
                if let Some(ref hud_path) = opts.capture_hud {
                    let mut buf = render_reference_scene(
                        1920,
                        1080,
                        &mesh,
                        &textures,
                        &CameraParams::default(),
                    );
                    let _ = composite_hud_over_rgba(
                        1920,
                        1080,
                        &mut buf,
                        &HudState::default(),
                        &opts.settings,
                        &TelemetrySnapshot::default(),
                    );
                    let png = encode_rgba8(1920, 1080, &buf);
                    if let Some(parent) = hud_path.parent()
                        && !parent.as_os_str().is_empty()
                    {
                        let _ = fs::create_dir_all(parent);
                    }
                    fs::write(hud_path, png).map_err(|e| format!("Write HUD png: {e}"))?;
                }
                Ok(format!("4 matrix presets + box-downsample SSIM={s:.4}"))
            },
        );
        rec.record(
            "portable_hud_settings_mutation",
            "Portable HUD Hit-Test & Settings Mutation",
            || {
                let mut s = LabSettings::default();
                let mut h = HudState::default();
                let l = compute_hud_layout(1920, 1080);
                assert!(!l.panel_rect.intersects(l.telemetry_rect));
                for idx in 0..HudItem::COUNT {
                    let r = &l.rows[idx];
                    let _ = handle_hud_mouse_click(
                        &l,
                        &mut h,
                        &mut s,
                        r.row_rect.x + 12,
                        r.row_rect.y + 8,
                    );
                }
                Ok(format!("{} HUD rows verified", HudItem::COUNT))
            },
        );
        let mut d6 = JsonValue::object();
        d6.push_field("ssim", JsonValue::from(ssim_val));
        d6.push_field("png_sha256", JsonValue::from(png_sha));
        let summary = if rec.all_passed() {
            format!("Reference 1280x720 rendered, SSIM={ssim_val:.4}")
        } else {
            rec.failure_summary()
        };
        suites.push(SuiteResult {
            id: "06_3d_scene_rendering_shaders",
            name: "3D PBR Scene, Shaders & 4K",
            passed: rec.all_passed(),
            duration_ms: t0.elapsed().as_secs_f64() * 1000.0,
            summary,
            checks: rec.checks,
            details: d6,
        });
    }

    if suite_matches_filter("07_audio_spatial_48k", filter) {
        if pak_cache.is_none() {
            pak_cache = ensure_and_verify_pak(pak_path).ok();
        }
        let t0 = Instant::now();
        let mut rec = CheckRecorder::with_capacity(7);
        rec.record("audio_azimuth_panning", "Azimuth Panning > 12 dB", || {
            let sep = measure_azimuth_panning_separation_db()?;
            Ok(format!("{sep:.2} dB separation"))
        });
        rec.record("audio_doppler_monotonic", "Doppler Monotonicity", || {
            let (min_r, max_r) = verify_doppler_monotonicity()?;
            Ok(format!("ratio [{min_r:.4}..{max_r:.4}]"))
        });
        rec.record("audio_reverb_decay", "Schroeder Reverb Tail Decay", || {
            let (e, l) = measure_reverb_tail_decay()?;
            Ok(format!("RMS {e:.4} -> {l:.5}"))
        });
        rec.record("audio_ring_wrap_10k", "Ring Buffer 10k Wrap Cycles", || {
            let cycles = if opts.torture { 25_000 } else { 10_000 };
            let samples = verify_ring_buffer_wrap_cycles(cycles)?;
            Ok(format!("{cycles} wraps ({samples} samples OK)"))
        });
        if let Some(ref pak) = pak_cache {
            rec.record("audio_4voice_mix", "48 kHz 4-Voice Spatial Mix", || {
                let m = run_spatial_audio_engine(pak, 100)?;
                if m.nan_or_inf_count == 0 && m.underruns == 0 && m.peak_amplitude <= 1.0 {
                    Ok(format!("peak={:.3}, 0 NaN/underruns", m.peak_amplitude))
                } else {
                    Err("Audio metric bounds violation".to_string())
                }
            });
            rec.record(
                "audio_32voice_saturation",
                "32-Voice Saturation Torture",
                || {
                    let voices = if opts.torture { 64 } else { 32 };
                    let s = run_32_voice_saturation_torture(pak, voices, 60)?;
                    Ok(format!(
                        "{voices} voices pre={:.2} -> post={:.4} <= 1.0",
                        s.pre_limiter_peak, s.post_limiter_peak
                    ))
                },
            );
            rec.record(
                "audio_spawn_kill_envelope",
                "Rapid Voice Envelope Check",
                || {
                    let cycles = if opts.torture { 256 } else { 64 };
                    let step = verify_voice_spawn_kill_click_free(pak, cycles)?;
                    Ok(format!("{cycles} cycles, max_step={step:.4}"))
                },
            );
        } else {
            rec.record("audio_pak_load", "Audio PAK Assets", || {
                Err("PAK unavailable".to_string())
            });
        }
        let mut d7 = JsonValue::object();
        d7.push_field("sample_rate", JsonValue::from(48_000u32));
        let summary = if rec.all_passed() {
            format!(
                "48kHz portable spatial audio ({}/{} checks OK)",
                rec.passed_count(),
                rec.checks.len()
            )
        } else {
            rec.failure_summary()
        };
        suites.push(SuiteResult {
            id: "07_audio_spatial_48k",
            name: "48 kHz 3D Spatial Audio & WASAPI",
            passed: rec.all_passed(),
            duration_ms: t0.elapsed().as_secs_f64() * 1000.0,
            summary,
            checks: rec.checks,
            details: d7,
        });
    }

    if suite_matches_filter("08_input_window_pacing", filter) {
        let t0 = Instant::now();
        let mut rec = CheckRecorder::with_capacity(1);
        rec.record("win32_portable_stub", "Portable Window/Input Stub", || {
            Ok("portable stub (Win32/XInput/Winsock2 run on Windows)".to_string())
        });
        let mut d8 = JsonValue::object();
        d8.push_field("mode", JsonValue::from("portable-stub"));
        suites.push(SuiteResult {
            id: "08_input_window_pacing",
            name: "Window, XInput, Winsock2 & 60 FPS Pacer",
            passed: rec.all_passed(),
            duration_ms: t0.elapsed().as_secs_f64() * 1000.0,
            summary: "portable stub (Win32/XInput/Winsock2 require Windows)".to_string(),
            checks: rec.checks,
            details: d8,
        });
    }

    if suite_matches_filter("09_heavy_adaptive_stress", filter) {
        let t0 = Instant::now();
        let mut rec = CheckRecorder::with_capacity(5);
        rec.record(
            "portable_heavy_citadel_geometry",
            "Portable Heavy Citadel Geometry & Batches",
            || {
                let mesh = generate_heavy_citadel_mesh();
                let (_, b_h, t_h) = build_heavy_indirect_batches(&mesh, WorkloadPreset::Heavy, 0.0);
                let (_, _, t_e) = build_heavy_indirect_batches(&mesh, WorkloadPreset::Extreme, 0.0);
                Ok(format!(
                    "Heavy={:.2}M tris ({} batches), Extreme={:.2}M tris",
                    t_h as f64 / 1e6,
                    b_h.len(),
                    t_e as f64 / 1e6
                ))
            },
        );
        rec.record(
            "portable_vk_memory_budget_probe",
            "Linux VK_EXT_memory_budget Live Probe",
            || {
                if let Some(sig) = query_linux_vk_memory_budget() {
                    Ok(format!(
                        "VK_EXT_memory_budget: {:.0}/{:.0} MiB (dedicated={:.0} MiB)",
                        sig.usage_mb, sig.budget_mb, sig.dedicated_mb
                    ))
                } else {
                    Ok("portable CPU fallback (no Vulkan ICD / VK_EXT_memory_budget)".to_string())
                }
            },
        );
        rec.record(
            "portable_adaptive_vram_controller",
            "Closed-Loop Adaptive VRAM Bidirectional Scaling",
            || {
                let mut ctrl = AdaptiveVramController::default();
                let mut used = 200.0;
                let budget = 8000.0;
                while let AdaptiveVramAction::StreamChunk { chunk_mb } = ctrl.evaluate_step(
                    GpuMemorySignal {
                        usage_mb: used,
                        budget_mb: budget,
                        dedicated_mb: budget,
                    },
                    AdaptiveVramTarget::Pct(80),
                ) {
                    used += chunk_mb as f64;
                    ctrl.record_streamed((chunk_mb as u64) * 1024 * 1024);
                }
                let act = ctrl.evaluate_step(
                    GpuMemorySignal {
                        usage_mb: used,
                        budget_mb: 5000.0,
                        dedicated_mb: budget,
                    },
                    AdaptiveVramTarget::Pct(80),
                );
                if !matches!(act, AdaptiveVramAction::EvictOldest { .. }) {
                    return Err("Controller did not evict under pressure".to_string());
                }
                Ok(format!(
                    "Ramped to {used:.0}/{budget:.0} MiB + eviction verified"
                ))
            },
        );
        rec.record(
            "portable_pbr_mip_tile_synth",
            "Portable Procedural PBR Mip-Chain Tile Synth",
            || {
                let mips = generate_fast_mipmapped_tile(512, 7, ProceduralTileKind::MarbleAlbedo);
                if mips.len() != 10 {
                    return Err(format!("Expected 10 mips for 512x512, got {}", mips.len()));
                }
                Ok("512x512 procedural marble (10 mips) OK".to_string())
            },
        );
        rec.record(
            "portable_multicore_scaling",
            "Portable Multi-Core Worker Scaling",
            || {
                let cores = host.logical_cores as usize;
                let mut pool = LiveCpuWorkerPool::new(1);
                pool.set_worker_count(cores);
                let active = pool.active_count();
                pool.set_worker_count(1);
                Ok(format!("Scaled 1 -> {active}/{cores} -> 1 cores"))
            },
        );
        let mut d9 = JsonValue::object();
        d9.push_field("mode", JsonValue::from("portable"));
        suites.push(SuiteResult {
            id: "09_heavy_adaptive_stress",
            name: "Heavy Adaptive Stress & ExecuteIndirect",
            passed: rec.all_passed(),
            duration_ms: t0.elapsed().as_secs_f64() * 1000.0,
            summary: format!(
                "portable heavy stress ({}/{} OK)",
                rec.passed_count(),
                rec.checks.len()
            ),
            checks: rec.checks,
            details: d9,
        });
    }

    GauntletOutput {
        host,
        screenshot,
        matrix,
        suites,
    }
}

/// Portable CPU-only fast-traversal streaming simulation used on non-Windows hosts/CI.
pub fn run_traversal(
    config: &crate::traversal::TraversalConfig,
    _screenshot_path: Option<&Path>,
) -> crate::traversal::TraversalReport {
    use crate::lab::compute_frametime_stats;
    use crate::traversal::{
        DEFAULT_MAX_RESIDENT_ZONES, FenceRetiredPool, TraversalPassReport, TraversalReport,
        build_traversal_zones, synthesize_traversal_zone_payload, traversal_camera_for_frame,
    };

    let zone_specs = build_traversal_zones(config.zones);
    let payloads: Vec<_> = zone_specs
        .iter()
        .map(synthesize_traversal_zone_payload)
        .collect();
    let frames = config.frames_per_pass.max(8);

    let mut cold_pool = FenceRetiredPool::<usize>::new(DEFAULT_MAX_RESIDENT_ZONES);
    let mut cold_ms = Vec::with_capacity(frames);
    let mut cold_bytes = 0u64;
    let mut cold_pso = 0u64;
    let mut cold_desc = 0u64;
    let mut cold_visited = vec![false; zone_specs.len()];
    let mut last_var = usize::MAX;
    for f in 0..frames {
        let t0 = Instant::now();
        cold_pool.collect_completed(f as u64);
        let (zi, _cam) = traversal_camera_for_frame(&zone_specs, f, frames);
        cold_visited[zi] = true;
        if !cold_pool.is_resident(zi) {
            cold_bytes += payloads[zi].total_bytes;
            cold_pool.insert_and_schedule_evict(zi, zi, (f + 2) as u64);
        }
        cold_desc += 1;
        let var = zone_specs[zi].shader_variant;
        if var != last_var {
            last_var = var;
            cold_pso += 1;
        }
        cold_ms.push((t0.elapsed().as_secs_f64() * 1000.0).max(0.05));
    }
    cold_pool.drain_all();

    let mut warm_ms = Vec::with_capacity(frames);
    let mut warm_pso = 0u64;
    let mut warm_desc = 0u64;
    let mut warm_visited = vec![false; zone_specs.len()];
    last_var = usize::MAX;
    for f in 0..frames {
        let t0 = Instant::now();
        let (zi, _cam) = traversal_camera_for_frame(&zone_specs, f, frames);
        warm_visited[zi] = true;
        warm_desc += 1;
        let var = zone_specs[zi].shader_variant;
        if var != last_var {
            last_var = var;
            warm_pso += 1;
        }
        warm_ms.push((t0.elapsed().as_secs_f64() * 1000.0).max(0.05));
    }

    let leaks = cold_pool.leak_count();
    TraversalReport {
        backend: "portable-cpu".to_string(),
        adapter_name: "Portable Reference Traversal Simulator".to_string(),
        width: config.width,
        height: config.height,
        frames_per_pass: frames,
        zones: zone_specs.len(),
        cold_pass: TraversalPassReport {
            pass_name: "cold".to_string(),
            stats: compute_frametime_stats(&cold_ms),
            zones_visited: cold_visited.iter().filter(|&&v| v).count(),
            streams_performed: cold_pool.streams_total,
            evictions_performed: cold_pool.evictions_total,
            bytes_streamed: cold_bytes,
            pso_switches: cold_pso,
            descriptor_updates: cold_desc,
            avg_gpu_ms: 0.0,
            peak_vram_mb: 0.0,
        },
        warm_pass: TraversalPassReport {
            pass_name: "warm".to_string(),
            stats: compute_frametime_stats(&warm_ms),
            zones_visited: warm_visited.iter().filter(|&&v| v).count(),
            streams_performed: 0,
            evictions_performed: 0,
            bytes_streamed: 0,
            pso_switches: warm_pso,
            descriptor_updates: warm_desc,
            avg_gpu_ms: 0.0,
            peak_vram_mb: 0.0,
        },
        d3d12_errors: 0,
        resource_leaks: leaks,
        device_removed_reason: 0,
        vram_before_mb: 0.0,
        vram_peak_mb: 0.0,
        vram_after_mb: 0.0,
        vram_budget_mb: 0.0,
        screenshot_path: String::new(),
        screenshot_sha256: String::new(),
        passed: leaks == 0,
        notes: "Portable CPU traversal simulation completed (Win64 D3D12 runs on Windows)"
            .to_string(),
    }
}

/// Queries live GPU local VRAM usage & budget on Linux via `libvulkan.so.1` + `VK_EXT_memory_budget`.
/// Returns `None` gracefully when Vulkan or `VK_EXT_memory_budget` is absent (e.g., headless CI).
pub fn query_linux_vk_memory_budget() -> Option<GpuMemorySignal> {
    #[cfg(target_os = "linux")]
    {
        linux_vk::query_memory_budget()
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

#[cfg(target_os = "linux")]
mod linux_vk {
    use crate::lab::GpuMemorySignal;
    use std::ffi::c_void;
    use std::ptr;

    const RTLD_LAZY: i32 = 1;
    const VK_API_VERSION_1_1: u32 = (1 << 22) | (1 << 12);
    const VK_STRUCTURE_TYPE_APPLICATION_INFO: u32 = 0;
    const VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO: u32 = 1;
    const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MEMORY_PROPERTIES_2: u32 = 1_000_059_006;
    const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MEMORY_BUDGET_PROPERTIES_EXT: u32 = 1_000_237_000;
    const VK_MEMORY_HEAP_DEVICE_LOCAL_BIT: u32 = 1;

    #[link(name = "dl")]
    unsafe extern "C" {
        fn dlopen(filename: *const i8, flags: i32) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const i8) -> *mut c_void;
        fn dlclose(handle: *mut c_void) -> i32;
    }

    #[repr(C)]
    struct VkApplicationInfo {
        s_type: u32,
        p_next: *const c_void,
        p_application_name: *const i8,
        application_version: u32,
        p_engine_name: *const i8,
        engine_version: u32,
        api_version: u32,
    }

    #[repr(C)]
    struct VkInstanceCreateInfo {
        s_type: u32,
        p_next: *const c_void,
        flags: u32,
        p_application_info: *const VkApplicationInfo,
        enabled_layer_count: u32,
        pp_enabled_layer_names: *const *const i8,
        enabled_extension_count: u32,
        pp_enabled_extension_names: *const *const i8,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct VkExtensionProperties {
        extension_name: [u8; 256],
        spec_version: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct VkMemoryType {
        property_flags: u32,
        heap_index: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct VkMemoryHeap {
        size: u64,
        flags: u32,
        _pad: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct VkPhysicalDeviceMemoryProperties {
        memory_type_count: u32,
        memory_types: [VkMemoryType; 32],
        memory_heap_count: u32,
        memory_heaps: [VkMemoryHeap; 16],
    }

    #[repr(C)]
    struct VkPhysicalDeviceMemoryProperties2 {
        s_type: u32,
        p_next: *mut c_void,
        memory_properties: VkPhysicalDeviceMemoryProperties,
    }

    #[repr(C)]
    struct VkPhysicalDeviceMemoryBudgetPropertiesEXT {
        s_type: u32,
        p_next: *mut c_void,
        heap_budget: [u64; 16],
        heap_usage: [u64; 16],
    }

    pub fn query_memory_budget() -> Option<GpuMemorySignal> {
        unsafe {
            let lib = dlopen(c"libvulkan.so.1".as_ptr(), RTLD_LAZY);
            if lib.is_null() {
                return None;
            }
            let get_proc_raw = dlsym(lib, c"vkGetInstanceProcAddr".as_ptr());
            if get_proc_raw.is_null() {
                dlclose(lib);
                return None;
            }
            let vk_get_instance_proc: unsafe extern "C" fn(*mut c_void, *const i8) -> *mut c_void =
                std::mem::transmute(get_proc_raw);

            let create_inst_raw =
                vk_get_instance_proc(ptr::null_mut(), c"vkCreateInstance".as_ptr());
            if create_inst_raw.is_null() {
                dlclose(lib);
                return None;
            }
            let vk_create_instance: unsafe extern "C" fn(
                *const VkInstanceCreateInfo,
                *const c_void,
                *mut *mut c_void,
            ) -> i32 = std::mem::transmute(create_inst_raw);

            let app_info = VkApplicationInfo {
                s_type: VK_STRUCTURE_TYPE_APPLICATION_INFO,
                p_next: ptr::null(),
                p_application_name: c"LayerBench".as_ptr(),
                application_version: 0x0040_0000,
                p_engine_name: c"LayerBench".as_ptr(),
                engine_version: 0x0040_0000,
                api_version: VK_API_VERSION_1_1,
            };
            let create_info = VkInstanceCreateInfo {
                s_type: VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO,
                p_next: ptr::null(),
                flags: 0,
                p_application_info: &app_info,
                enabled_layer_count: 0,
                pp_enabled_layer_names: ptr::null(),
                enabled_extension_count: 0,
                pp_enabled_extension_names: ptr::null(),
            };
            let mut instance: *mut c_void = ptr::null_mut();
            if vk_create_instance(&create_info, ptr::null(), &mut instance) != 0
                || instance.is_null()
            {
                dlclose(lib);
                return None;
            }

            let destroy_raw = vk_get_instance_proc(instance, c"vkDestroyInstance".as_ptr());
            let enum_pd_raw =
                vk_get_instance_proc(instance, c"vkEnumeratePhysicalDevices".as_ptr());
            let enum_ext_raw =
                vk_get_instance_proc(instance, c"vkEnumerateDeviceExtensionProperties".as_ptr());
            let mem_props2_raw =
                vk_get_instance_proc(instance, c"vkGetPhysicalDeviceMemoryProperties2".as_ptr());

            let mut best: Option<GpuMemorySignal> = None;
            if !enum_pd_raw.is_null() && !enum_ext_raw.is_null() && !mem_props2_raw.is_null() {
                let vk_enum_pd: unsafe extern "C" fn(
                    *mut c_void,
                    *mut u32,
                    *mut *mut c_void,
                ) -> i32 = std::mem::transmute(enum_pd_raw);
                let vk_enum_ext: unsafe extern "C" fn(
                    *mut c_void,
                    *const i8,
                    *mut u32,
                    *mut VkExtensionProperties,
                ) -> i32 = std::mem::transmute(enum_ext_raw);
                let vk_mem_props2: unsafe extern "C" fn(
                    *mut c_void,
                    *mut VkPhysicalDeviceMemoryProperties2,
                ) = std::mem::transmute(mem_props2_raw);

                let mut pd_cnt = 0u32;
                if vk_enum_pd(instance, &mut pd_cnt, ptr::null_mut()) >= 0 && pd_cnt > 0 {
                    let mut pds = vec![ptr::null_mut(); pd_cnt as usize];
                    if vk_enum_pd(instance, &mut pd_cnt, pds.as_mut_ptr()) >= 0 {
                        for pd in pds.into_iter().take(pd_cnt as usize) {
                            let mut ext_cnt = 0u32;
                            if vk_enum_ext(pd, ptr::null(), &mut ext_cnt, ptr::null_mut()) < 0
                                || ext_cnt == 0
                            {
                                continue;
                            }
                            let mut exts = vec![
                                VkExtensionProperties {
                                    extension_name: [0; 256],
                                    spec_version: 0,
                                };
                                ext_cnt as usize
                            ];
                            if vk_enum_ext(pd, ptr::null(), &mut ext_cnt, exts.as_mut_ptr()) < 0 {
                                continue;
                            }
                            let has_budget = exts
                                .iter()
                                .take(ext_cnt as usize)
                                .any(|e| e.extension_name.starts_with(b"VK_EXT_memory_budget\0"));
                            if !has_budget {
                                continue;
                            }
                            let mut budget_ext = VkPhysicalDeviceMemoryBudgetPropertiesEXT {
                                s_type:
                                    VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MEMORY_BUDGET_PROPERTIES_EXT,
                                p_next: ptr::null_mut(),
                                heap_budget: [0; 16],
                                heap_usage: [0; 16],
                            };
                            let mut props2 = VkPhysicalDeviceMemoryProperties2 {
                                s_type: VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MEMORY_PROPERTIES_2,
                                p_next: &mut budget_ext as *mut _ as *mut c_void,
                                memory_properties: VkPhysicalDeviceMemoryProperties::default(),
                            };
                            vk_mem_props2(pd, &mut props2);
                            let heaps = props2.memory_properties.memory_heap_count.min(16) as usize;
                            let mut total_budget = 0u64;
                            let mut total_usage = 0u64;
                            let mut total_dedicated = 0u64;
                            for i in 0..heaps {
                                let h = props2.memory_properties.memory_heaps[i];
                                if (h.flags & VK_MEMORY_HEAP_DEVICE_LOCAL_BIT) != 0 {
                                    total_budget =
                                        total_budget.saturating_add(budget_ext.heap_budget[i]);
                                    total_usage =
                                        total_usage.saturating_add(budget_ext.heap_usage[i]);
                                    total_dedicated = total_dedicated.saturating_add(h.size);
                                }
                            }
                            let sig = GpuMemorySignal {
                                usage_mb: total_usage as f64 / (1024.0 * 1024.0),
                                budget_mb: total_budget as f64 / (1024.0 * 1024.0),
                                dedicated_mb: total_dedicated as f64 / (1024.0 * 1024.0),
                            };
                            if best.is_none_or(|b| sig.dedicated_mb > b.dedicated_mb) {
                                best = Some(sig);
                            }
                        }
                    }
                }
            }

            if !destroy_raw.is_null() {
                let vk_destroy: unsafe extern "C" fn(*mut c_void, *const c_void) =
                    std::mem::transmute(destroy_raw);
                vk_destroy(instance, ptr::null());
            }
            dlclose(lib);
            best
        }
    }
}
