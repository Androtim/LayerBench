//! Suite 09: Heavy Adaptive Stress, ExecuteIndirect, Closed-Loop VRAM Streaming,
//! Multi-Core CPU Scaling, and Extreme 64-Op IOCP Async I/O Conformance Checks.

use super::d3d12_v3::D3d12LabRenderer;
use super::ffi::QpcClock;
use super::vfs::LiveIocpStreamWorker;
use crate::heavy_assets::{build_heavy_indirect_batches, generate_heavy_citadel_mesh};
use crate::json::JsonValue;
use crate::lab::{
    AdaptiveVramTarget, LabSettings, LiveCpuWorkerPool, ResolutionPreset, RtMode, WorkloadPreset,
};
use crate::pak::AssetPack;
use crate::platform::{CheckRecorder, RunOptions, SuiteResult};
use crate::scene::CameraParams;
use std::path::Path;
use std::time::Duration;

pub fn run_suite(pak_path: &Path, pak: Option<&AssetPack>, opts: &RunOptions) -> SuiteResult {
    let clock = QpcClock::new();
    let t0 = clock.now_ticks();
    let torture = opts.torture;

    let Some(pak) = pak else {
        let mut rec = CheckRecorder::with_capacity(1);
        rec.record("heavy_pak_load", "Load PAK for Heavy Suite", || {
            Err("PAK unavailable".to_string())
        });
        let mut d = JsonValue::object();
        d.push_field("error", JsonValue::from("PAK unavailable"));
        return SuiteResult {
            id: "09_heavy_adaptive_stress",
            name: "Heavy Adaptive Stress & ExecuteIndirect",
            passed: false,
            duration_ms: clock.elapsed_ms(t0, clock.now_ticks()),
            summary: "PAK unavailable".to_string(),
            checks: rec.checks,
            details: d,
        };
    };

    let mut rec = CheckRecorder::with_capacity(16);

    // 1. Procedural Heavy Citadel Geometry Synthesis
    rec.record(
        "heavy_citadel_geometry_synthesis",
        "Heavy Citadel Geometry Synthesis (>1.5M Tris)",
        || {
            let mesh = generate_heavy_citadel_mesh();
            let finite = mesh.vertices.iter().all(|v| {
                v.pos.iter().all(|f| f.is_finite()) && v.normal.iter().all(|f| f.is_finite())
            });
            if !finite || mesh.ranges.len() != 8 {
                return Err("Invalid heavy citadel mesh".to_string());
            }
            let (inst_h, batches_h, tris_h) =
                build_heavy_indirect_batches(&mesh, WorkloadPreset::Heavy, 0.25);
            let (inst_e, _, tris_e) =
                build_heavy_indirect_batches(&mesh, WorkloadPreset::Extreme, 0.25);
            if tris_h < 1_500_000 || tris_e < 3_000_000 {
                return Err(format!(
                    "Insufficient triangle density: heavy={tris_h}, extreme={tris_e}"
                ));
            }
            Ok(format!(
                "Heavy={:.2}M tris ({} inst/{} batches), Extreme={:.2}M tris ({} inst)",
                tris_h as f64 / 1e6,
                inst_h.len(),
                batches_h.len(),
                tris_e as f64 / 1e6,
                inst_e.len()
            ))
        },
    );

    let mut renderer_opt = D3d12LabRenderer::new_offscreen(pak, 1280, 720).ok();

    // 2. ExecuteIndirect Command Signature + 32-Batch Citadel Render
    rec.record(
        "execute_indirect_multi_batch_draw",
        "ExecuteIndirect Multi-Batch Citadel Render",
        || {
            let r = renderer_opt
                .as_mut()
                .ok_or_else(|| "D3D12LabRenderer unavailable".to_string())?;
            let mut s = LabSettings {
                rt_supported: r.rt_supported(),
                rt_tier: r.rt_tier(),
                ..Default::default()
            };
            s.apply_workload_preset(WorkloadPreset::Heavy);
            s.vram_target = AdaptiveVramTarget::Off;
            let rgba = r
                .render_offscreen_frame(&CameraParams::default(), &s, None, true)?
                .ok_or_else(|| "Empty ExecuteIndirect readback".to_string())?;
            if !frame_has_detail(&rgba) || r.last_indirect_batches() < 25 {
                return Err(format!(
                    "ExecuteIndirect render invalid: batches={}",
                    r.last_indirect_batches()
                ));
            }
            if r.device_removed_reason() != 0 {
                return Err("Device removed during ExecuteIndirect render".to_string());
            }
            Ok(format!(
                "{} indirect batches, {:.2}M tris/frame rendered cleanly",
                r.last_indirect_batches(),
                r.last_triangles_per_frame() as f64 / 1e6
            ))
        },
    );

    // 3. ExecuteIndirect GPU CountBuffer + Bounds Clamping
    rec.record(
        "execute_indirect_gpu_count_buffer",
        "ExecuteIndirect GPU CountBuffer & Clamp",
        || {
            let r = renderer_opt
                .as_mut()
                .ok_or_else(|| "D3D12LabRenderer unavailable".to_string())?;
            r.run_indirect_count_buffer_probe()
        },
    );

    // 4. Compute Shader UAV -> INDIRECT_ARGUMENT Dynamic Batch Gen
    rec.record(
        "compute_shader_indirect_arg_gen",
        "Compute Shader UAV Indirect Argument Gen",
        || {
            let r = renderer_opt
                .as_mut()
                .ok_or_else(|| "D3D12LabRenderer unavailable".to_string())?;
            r.run_compute_indirect_arg_probe()
        },
    );

    // 5. Procedural 4K / 2K / 1K Mipmapped Texture + Storage Buffer Upload
    rec.record(
        "procedural_4k_2k_1k_mip_textures",
        "4K/2K/1K Mipmapped PBR Tiles & Storage Buffer",
        || {
            let r = renderer_opt
                .as_mut()
                .ok_or_else(|| "D3D12LabRenderer unavailable".to_string())?;
            let bytes = r.force_stream_one_chunk(128)?;
            if r.device_removed_reason() != 0 {
                return Err("Device removed uploading 4K/2K/1K chunk".to_string());
            }
            Ok(format!(
                "Uploaded 4K(13mips)+2K(12mips)+1K(11mips)+16MiB buf ({:.1} MiB)",
                bytes as f64 / (1024.0 * 1024.0)
            ))
        },
    );

    // 6. Live IDXGIAdapter3::QueryVideoMemoryInfo Signal & Delta
    rec.record(
        "dxgi_live_vram_budget_signal",
        "Live IDXGIAdapter3 VRAM Budget & Usage Signal",
        || {
            let r = renderer_opt
                .as_mut()
                .ok_or_else(|| "D3D12LabRenderer unavailable".to_string())?;
            let before = r.gpu_memory_signal();
            let comp = r.alloc_competing_vram_blocks(2, 128);
            let during = r.gpu_memory_signal();
            drop(comp);
            let after = r.gpu_memory_signal();
            if before.budget_mb < 256.0 || during.usage_mb <= before.usage_mb + 64.0 {
                return Err(format!(
                    "VRAM signal delta too small: {:.1}->{:.1}->{:.1} / {:.0} MiB",
                    before.usage_mb, during.usage_mb, after.usage_mb, before.budget_mb
                ));
            }
            Ok(format!(
                "Live DXGI signal: {:.0}->{:.0}->{:.0} / {:.0} MiB budget",
                before.usage_mb, during.usage_mb, after.usage_mb, before.budget_mb
            ))
        },
    );

    // 7. Closed-Loop Adaptive VRAM Ramp Toward Target %
    let test_target = if torture {
        AdaptiveVramTarget::Pct(75)
    } else {
        AdaptiveVramTarget::Pct(50)
    };
    rec.record(
        "adaptive_vram_closed_loop_ramp",
        "Closed-Loop Adaptive VRAM Ramp to Target %",
        || {
            let r = renderer_opt
                .as_mut()
                .ok_or_else(|| "D3D12LabRenderer unavailable".to_string())?;
            r.ramp_adaptive_vram_to_target(test_target, 120)?;
            let sig = r.gpu_memory_signal();
            let st = r.adaptive_vram_stats(test_target);
            let pct_reached = sig.usage_pct();
            let want_pct = test_target.target_pct().unwrap_or(50) as f64;
            if st.resident_chunks == 0 || pct_reached + 8.0 < want_pct {
                return Err(format!(
                    "VRAM ramp fell short: {:.1}% vs target {:.0}% ({} chunks)",
                    pct_reached, want_pct, st.resident_chunks
                ));
            }
            Ok(format!(
                "Ramped to {:.0}/{:.0} MiB ({:.1}%, {} chunks, {:.0} MiB streamed)",
                sig.usage_mb, sig.budget_mb, pct_reached, st.resident_chunks, st.streamed_mb
            ))
        },
    );

    // 8. Bidirectional Pressure Eviction Response
    let mut competing_blocks = Vec::new();
    rec.record(
        "adaptive_vram_pressure_eviction",
        "Bidirectional VRAM Pressure Eviction Response",
        || {
            let r = renderer_opt
                .as_mut()
                .ok_or_else(|| "D3D12LabRenderer unavailable".to_string())?;
            let sig_before = r.gpu_memory_signal();
            let st_before = r.adaptive_vram_stats(test_target);
            let pressure_blocks = ((sig_before.budget_mb * 0.25) / 128.0).clamp(4.0, 48.0) as usize;
            competing_blocks = r.alloc_competing_vram_blocks(pressure_blocks, 128);
            let sig_pressured = r.gpu_memory_signal();

            let _ = r.tick_adaptive_vram(test_target, true)?;
            let sig_after = r.gpu_memory_signal();
            let st_after = r.adaptive_vram_stats(test_target);
            if st_after.evicted_chunks <= st_before.evicted_chunks {
                return Err(format!(
                    "Controller failed to evict under pressure (usage {:.0}->{:.0}/{:.0} MiB)",
                    sig_before.usage_mb, sig_pressured.usage_mb, sig_pressured.budget_mb
                ));
            }
            Ok(format!(
                "Pressure {:.0}->{:.0} MiB evicted {} chunks -> {:.0} MiB ({} resident)",
                sig_before.usage_mb,
                sig_pressured.usage_mb,
                st_after.evicted_chunks - st_before.evicted_chunks,
                sig_after.usage_mb,
                st_after.resident_chunks
            ))
        },
    );

    // 9. Bidirectional Headroom Recovery Re-Stream
    rec.record(
        "adaptive_vram_headroom_recovery",
        "Bidirectional VRAM Headroom Recovery Re-Stream",
        || {
            let r = renderer_opt
                .as_mut()
                .ok_or_else(|| "D3D12LabRenderer unavailable".to_string())?;
            drop(std::mem::take(&mut competing_blocks));
            let sig_released = r.gpu_memory_signal();
            r.ramp_adaptive_vram_to_target(test_target, 64)?;
            let sig_recovered = r.gpu_memory_signal();
            let st = r.adaptive_vram_stats(test_target);
            if st.restreamed_chunks == 0 || sig_recovered.usage_mb <= sig_released.usage_mb {
                return Err(format!(
                    "Headroom recovery did not re-stream: {:.0}->{:.0} MiB, restreamed={}",
                    sig_released.usage_mb, sig_recovered.usage_mb, st.restreamed_chunks
                ));
            }
            Ok(format!(
                "Recovered {:.0}->{:.0}/{:.0} MiB ({} re-streamed, {} resident)",
                sig_released.usage_mb,
                sig_recovered.usage_mb,
                sig_recovered.budget_mb,
                st.restreamed_chunks,
                st.resident_chunks
            ))
        },
    );

    // 10. Active GPU Sampling of Rotating Streamed Textures & Storage Buffers
    rec.record(
        "streamed_textures_active_sampling",
        "Active Rotating Sampling of Streamed VRAM Tiles",
        || {
            let r = renderer_opt
                .as_mut()
                .ok_or_else(|| "D3D12LabRenderer unavailable".to_string())?;
            let s = LabSettings {
                workload_preset: WorkloadPreset::Heavy,
                vram_target: test_target,
                point_lights: 8,
                ..Default::default()
            };
            let img_streamed_0 = r
                .render_offscreen_frame(&CameraParams::default(), &s, None, true)?
                .unwrap();
            let img_streamed_1 = r
                .render_offscreen_frame(&CameraParams::default(), &s, None, true)?
                .unwrap();
            // Clear streamed chunks and compare rendered pixels
            let _ = r.tick_adaptive_vram(AdaptiveVramTarget::Off, true)?;
            let mut s_off = s.clone();
            s_off.vram_target = AdaptiveVramTarget::Off;
            let img_unstreamed = r
                .render_offscreen_frame(&CameraParams::default(), &s_off, None, true)?
                .unwrap();
            if img_streamed_0 == img_unstreamed || img_streamed_0 == img_streamed_1 {
                return Err(
                    "Rotating streamed texture sampling did not alter active pixel output"
                        .to_string(),
                );
            }
            Ok("Rotating t8..t15 streamed PBR tiles + t16 buffer actively shaded".to_string())
        },
    );

    // 11. Heavy Preset 720p Full Multi-Pass Render Verification
    rec.record(
        "heavy_preset_720p_render",
        "Heavy Preset 720p Multi-Pass Render",
        || {
            let r = renderer_opt
                .as_mut()
                .ok_or_else(|| "D3D12LabRenderer unavailable".to_string())?;
            let mut s = LabSettings {
                rt_supported: r.rt_supported(),
                rt_tier: r.rt_tier(),
                ..Default::default()
            };
            s.apply_workload_preset(WorkloadPreset::Heavy);
            s.resolution = ResolutionPreset::Res720p;
            s.vram_target = AdaptiveVramTarget::Off;
            let _ = r.render_offscreen_frame(&CameraParams::default(), &s, None, false)?;
            let rgba = r
                .render_offscreen_frame(&CameraParams::default(), &s, None, true)?
                .unwrap();
            let opaque = rgba.as_chunks::<4>().0.iter().all(|px| px[3] == 255);
            if !opaque || !frame_has_detail(&rgba) || r.last_triangles_per_frame() < 1_500_000 {
                return Err("Heavy 720p render failed invariants".to_string());
            }
            Ok(format!(
                "1280x720 Heavy: {:.2}M tris/frm, {} draws, GPU={:.2}ms",
                r.last_triangles_per_frame() as f64 / 1e6,
                r.last_draw_calls(),
                r.last_gpu_ms()
            ))
        },
    );

    // 12. Heavy Preset 1080p Render & Performance Verification
    rec.record(
        "heavy_preset_1080p_benchmark",
        "Heavy Preset 1080p ExecuteIndirect Benchmark",
        || {
            let r = renderer_opt
                .as_mut()
                .ok_or_else(|| "D3D12LabRenderer unavailable".to_string())?;
            r.resize_offscreen(1920, 1080)?;
            let mut s = LabSettings {
                rt_supported: r.rt_supported(),
                rt_tier: r.rt_tier(),
                ..Default::default()
            };
            s.apply_workload_preset(WorkloadPreset::Heavy);
            s.resolution = ResolutionPreset::Res1080p;
            s.vram_target = AdaptiveVramTarget::Off;
            let _ = r.render_offscreen_frame(&CameraParams::default(), &s, None, false)?;
            let t_start = clock.now_ticks();
            for _ in 0..4 {
                let _ = r.render_offscreen_frame(&CameraParams::default(), &s, None, false)?;
            }
            let elapsed = clock.elapsed_ms(t_start, clock.now_ticks()).max(0.1);
            let fps = 4000.0 / elapsed;
            let rgba = r
                .render_offscreen_frame(&CameraParams::default(), &s, None, true)?
                .unwrap();
            if rgba.len() != 1920 * 1080 * 4 || !frame_has_detail(&rgba) {
                return Err("Heavy 1080p output invalid".to_string());
            }
            Ok(format!(
                "1920x1080 Heavy: {:.1} FPS (GPU={:.2}ms, {:.2}M tris/frm)",
                fps,
                r.last_gpu_ms(),
                r.last_triangles_per_frame() as f64 / 1e6
            ))
        },
    );

    // 13. Extreme Preset Doubled Geometry / 64 Lights / 2x RT Rays Render
    rec.record(
        "extreme_preset_multi_pass_render",
        "Extreme Preset (2x Geo/RT + 64 Lights) Render",
        || {
            let r = renderer_opt
                .as_mut()
                .ok_or_else(|| "D3D12LabRenderer unavailable".to_string())?;
            r.resize_offscreen(1280, 720)?;
            let mut s = LabSettings {
                rt_supported: r.rt_supported(),
                rt_tier: r.rt_tier(),
                ..Default::default()
            };
            s.apply_workload_preset(WorkloadPreset::Extreme);
            s.resolution = ResolutionPreset::Res720p;
            s.vram_target = AdaptiveVramTarget::Off;
            if r.rt_supported() {
                s.rt_mode = RtMode::ShadowsAndReflections;
            }
            let rgba = r
                .render_offscreen_frame(&CameraParams::default(), &s, None, true)?
                .unwrap();
            if !frame_has_detail(&rgba)
                || r.last_triangles_per_frame() < 3_000_000
                || r.device_removed_reason() != 0
            {
                return Err(format!(
                    "Extreme render failed: tris={}, dev_reason=0x{:08X}",
                    r.last_triangles_per_frame(),
                    r.device_removed_reason() as u32
                ));
            }
            Ok(format!(
                "Extreme 1280x720: {:.2}M tris/frm, 64 lights, {} indirect batches, GPU={:.2}ms",
                r.last_triangles_per_frame() as f64 / 1e6,
                r.last_indirect_batches(),
                r.last_gpu_ms()
            ))
        },
    );

    // 14. Multi-Core CPU Stress Scaling up to available_parallelism()
    rec.record(
        "multicore_cpu_all_cores_scaling",
        "Multi-Core CPU Scaling to available_parallelism()",
        || {
            let total_cores = std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(4);
            let mut pool = LiveCpuWorkerPool::new(1);
            pool.set_heavy_stress(true);
            let half = (total_cores / 2).max(1);
            pool.set_worker_count(half);
            let active_half = pool.active_count();
            pool.set_worker_count(total_cores);
            let active_all = pool.active_count();
            let t_before = pool.total_work_ticks();
            std::thread::sleep(Duration::from_millis(35));
            let t_after = pool.total_work_ticks();
            pool.set_heavy_stress(false);
            pool.set_worker_count(1);
            let active_down = pool.active_count();

            if active_half != half
                || active_all != total_cores
                || active_down != 1
                || t_after <= t_before
            {
                return Err(format!(
                    "CPU scaling mismatch: {active_half}/{active_all}/{active_down} ticks={t_before}->{t_after}"
                ));
            }
            Ok(format!(
                "Scaled 1->{half}->{total_cores}->{active_down} cores (+{} ALU/FP ticks)",
                t_after - t_before
            ))
        },
    );

    // 15. Continuous 64-Op Overlapped IOCP Async Streaming (Extreme I/O)
    rec.record(
        "extreme_iocp_64op_async_streaming",
        "Extreme Continuous 64-Op Overlapped IOCP Stream",
        || {
            let worker = LiveIocpStreamWorker::start(pak_path)?;
            std::thread::sleep(Duration::from_millis(75));
            let ops = worker.ops_completed();
            let bytes = worker.bytes_streamed();
            let mbps = worker.mb_per_sec();
            let errs = worker.errors();
            drop(worker);
            if ops < 64 || bytes == 0 || errs != 0 {
                return Err(format!(
                    "Continuous IOCP stream insufficient: ops={ops}, bytes={bytes}, errs={errs}"
                ));
            }
            Ok(format!(
                "{ops} completions, {:.2} MiB streamed ({mbps:.1} MB/s, 0 errors)",
                bytes as f64 / (1024.0 * 1024.0)
            ))
        },
    );

    // 16. Clean Teardown & Zero Device Removal Audit
    rec.record(
        "heavy_stress_clean_teardown",
        "Heavy Adaptive Stress Clean Teardown & VRAM Release",
        || {
            let mut before_drop = 0.0;
            if let Some(r) = renderer_opt.as_mut() {
                before_drop = r.gpu_memory_signal().usage_mb;
                if r.device_removed_reason() != 0 {
                    return Err("Device removed prior to teardown".to_string());
                }
            }
            drop(renderer_opt.take());
            let probe = D3d12LabRenderer::new_offscreen(pak, 256, 256)?;
            let after_drop = probe.gpu_memory_signal();
            if probe.device_removed_reason() != 0 {
                return Err("Device removed after heavy teardown".to_string());
            }
            Ok(format!(
                "Clean teardown: VRAM {before_drop:.0}->{:.0}/{:.0} MiB, DeviceRemoved=0x0",
                after_drop.usage_mb, after_drop.budget_mb
            ))
        },
    );

    let elapsed_ms = clock.elapsed_ms(t0, clock.now_ticks());
    let passed = rec.all_passed();
    let mut details = JsonValue::object();
    details.push_field("passed_checks", JsonValue::from(rec.passed_count()));
    details.push_field("total_checks", JsonValue::from(rec.checks.len()));
    details.push_field("torture", JsonValue::from(torture));

    let summary = if passed {
        format!(
            "ExecuteIndirect + Adaptive VRAM + All-Core + IOCP, {}/{} checks OK",
            rec.passed_count(),
            rec.checks.len()
        )
    } else {
        rec.failure_summary()
    };

    SuiteResult {
        id: "09_heavy_adaptive_stress",
        name: "Heavy Adaptive Stress & ExecuteIndirect",
        passed,
        duration_ms: elapsed_ms,
        summary,
        checks: rec.checks,
        details,
    }
}

fn frame_has_detail(rgba: &[u8]) -> bool {
    let mut uniq = std::collections::HashSet::with_capacity(64);
    let step = (rgba.len() / 4 / 256).max(1);
    for (idx, px) in rgba.as_chunks::<4>().0.iter().enumerate() {
        if idx % step == 0 {
            uniq.insert(((px[0] as u32) << 16) | ((px[1] as u32) << 8) | (px[2] as u32));
            if uniq.len() >= 24 {
                return true;
            }
        }
    }
    false
}
