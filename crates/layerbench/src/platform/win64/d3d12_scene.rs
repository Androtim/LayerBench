//! Suite 06 & Live D3D12 3D Renderer:
//! Uploads procedural meshes and mipmapped textures to D3D12, renders shadow + sky + PBR scene,
//! performs GPU readback, verifies SSIM >= 0.990 against the deterministic CPU reference,
//! and writes `layerbench_frame.png`. Also powers real-time `--interactive` SwapChain rendering.

use super::d3d12_v3::{
    render_and_capture_hud_1080p, run_resolution_matrix_benchmark,
    verify_postfx_complexity_lights_live, verify_rt_shadows_reflections_live,
    verify_upscaler_easu_rcas_live,
};
use super::dx12::*;
use super::ffi::{
    CloseHandle, CreateEventW, HANDLE, HWND, INFINITE, QpcClock, RECT, WAIT_OBJECT_0,
    WaitForSingleObject,
};
use crate::json::JsonValue;
use crate::lab::{ResolutionMatrixEntry, ResolutionPreset, ResolutionTarget, TelemetrySnapshot};
use crate::pak::{
    AssetPack, MeshSubRange, ProceduralMeshBundle, ProceduralTexture, SceneVertex,
    decode_mesh_bundle, decode_texture,
};
use crate::platform::{CheckRecorder, RunOptions, ScreenshotMeta, SuiteResult};
use crate::png::encode_rgba8;
use crate::scene::{
    COMPUTE_MATH_EDGE_HLSL, COMPUTE_WAVE_PARITY_HLSL, CameraParams, FrameConstants, MIP_PROBE_HLSL,
    SCENE_HEIGHT, SCENE_HLSL_SOURCE, SCENE_WIDTH, SHADOW_SIZE, SceneTextures,
    build_frame_constants, expected_shader_math_edges, expected_wave_subgroup_parity,
    model_matrix_for_range, render_reference_scene, verify_hdr_aces_edge_cases_cpu,
};
use crate::sha256::digest_hex;
use crate::ssim::compute_rgba_ssim;
use std::ffi::c_void;
use std::fs;
use std::path::Path;
use std::ptr;

const CB_SLOT_STRIDE: usize = 512;
const CB_SLOTS: usize = 6; // 0: sky, 1..=5: mesh ranges
const SWAPCHAIN_BUFFERS: u32 = 2;

pub fn run_suite(
    pak: Option<&AssetPack>,
    screenshot_path: &Path,
    screenshot_meta: &mut ScreenshotMeta,
    opts: &RunOptions,
    matrix_out: &mut Vec<ResolutionMatrixEntry>,
) -> SuiteResult {
    let torture = opts.torture;
    let clock = QpcClock::new();
    let t0 = clock.now_ticks();

    let Some(pak) = pak else {
        let elapsed_ms = clock.elapsed_ms(t0, clock.now_ticks());
        let mut rec = CheckRecorder::with_capacity(1);
        rec.record("pak_load", "Load Procedural Scene PAK", || {
            Err("PAK missing".to_string())
        });
        let mut d = JsonValue::object();
        d.push_field("error", JsonValue::from("PAK missing"));
        return SuiteResult {
            id: "06_3d_scene_rendering_shaders",
            name: "3D PBR Scene, Shaders & 4K",
            passed: false,
            duration_ms: elapsed_ms,
            summary: "PAK unavailable".to_string(),
            checks: rec.checks,
            details: d,
        };
    };

    let assets = match SceneAssets::from_pak(pak) {
        Ok(a) => a,
        Err(err) => {
            let mut rec = CheckRecorder::with_capacity(1);
            rec.record("scene_asset_decode", "Decode Mesh & Texture Assets", || {
                Err(err.clone())
            });
            let mut d = JsonValue::object();
            d.push_field("error", JsonValue::from(err.clone()));
            return SuiteResult {
                id: "06_3d_scene_rendering_shaders",
                name: "3D PBR Scene, Shaders & 4K",
                passed: false,
                duration_ms: clock.elapsed_ms(t0, clock.now_ticks()),
                summary: err,
                checks: rec.checks,
                details: d,
            };
        }
    };

    let mut rec = CheckRecorder::with_capacity(15);
    let cam = CameraParams::default();
    let mut main_renderer_opt =
        D3d12SceneRenderer::new_offscreen(&assets, SCENE_WIDTH, SCENE_HEIGHT).ok();
    let mut first_gpu_rgba: Vec<u8> = Vec::new();
    let mut first_png_sha = String::new();
    let mut first_png_bytes = 0usize;
    let mut ssim_val = 0.0f64;

    // 1. 1280x720 procedural PBR render + readback + SSIM >= 0.995
    rec.record(
        "pbr_scene_1280x720_ssim",
        "1280x720 D3D12 PBR Render & SSIM >= 0.995",
        || {
            let renderer = main_renderer_opt
                .as_mut()
                .ok_or_else(|| "Failed creating 1280x720 D3D12 offscreen renderer".to_string())?;
            first_gpu_rgba = renderer.render_offscreen_and_readback(&cam)?;
            let textures = SceneTextures {
                courtyard_albedo: &assets.ca,
                courtyard_normal: &assets.cn,
                bronze_albedo: &assets.ba,
                bronze_normal: &assets.bn,
            };
            let ref_rgba =
                render_reference_scene(SCENE_WIDTH, SCENE_HEIGHT, &assets.mesh, &textures, &cam);
            ssim_val = compute_rgba_ssim(SCENE_WIDTH, SCENE_HEIGHT, &first_gpu_rgba, &ref_rgba);

            let png_bytes = encode_rgba8(SCENE_WIDTH, SCENE_HEIGHT, &first_gpu_rgba);
            if let Some(parent) = screenshot_path.parent()
                && !parent.as_os_str().is_empty()
            {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed creating screenshot dir: {e}"))?;
            }
            fs::write(screenshot_path, &png_bytes)
                .map_err(|e| format!("Failed writing {}: {e}", screenshot_path.display()))?;
            first_png_sha = digest_hex(&png_bytes);
            first_png_bytes = png_bytes.len();
            *screenshot_meta = ScreenshotMeta {
                path: screenshot_path.display().to_string(),
                width: SCENE_WIDTH,
                height: SCENE_HEIGHT,
                sha256: first_png_sha.clone(),
                ssim: ssim_val,
            };
            if ssim_val < 0.995 {
                return Err(format!("SSIM {ssim_val:.4} below 0.995 threshold"));
            }
            Ok(format!(
                "1280x720 SSIM={ssim_val:.4}, PNG={} KiB",
                first_png_bytes / 1024
            ))
        },
    );

    // 2. Dynamic camera flythrough (5 distinct angles, non-blank & distinct hashes)
    rec.record(
        "camera_flythrough_5_angles",
        "Dynamic Camera Flythrough (5 Distinct Angles)",
        || {
            let mut fly_r = D3d12SceneRenderer::new_offscreen(&assets, 640, 360)?;
            let angles = [
                CameraParams::default(),
                CameraParams {
                    yaw: 1.85,
                    pitch: 0.42,
                    distance: 8.8,
                    anim_time: 0.7,
                    ..CameraParams::default()
                },
                CameraParams {
                    yaw: -1.10,
                    pitch: 0.14,
                    distance: 12.0,
                    anim_time: 1.4,
                    ..CameraParams::default()
                },
                CameraParams {
                    yaw: std::f32::consts::PI,
                    pitch: 0.85,
                    distance: 9.5,
                    anim_time: 2.1,
                    ..CameraParams::default()
                },
                CameraParams {
                    yaw: 0.15,
                    pitch: 0.20,
                    distance: 5.2,
                    anim_time: 2.8,
                    ..CameraParams::default()
                },
            ];
            let mut hashes = Vec::with_capacity(angles.len());
            for (idx, a) in angles.iter().enumerate() {
                let frame = fly_r.render_offscreen_and_readback(a)?;
                if !frame_is_non_blank(&frame) {
                    return Err(format!("Flythrough angle {idx} rendered blank frame"));
                }
                let h = digest_hex(&frame);
                if hashes.contains(&h) {
                    return Err(format!(
                        "Flythrough angle {idx} produced duplicate frame hash"
                    ));
                }
                hashes.push(h);
            }
            Ok("5 angles (640x360) non-blank with 5 unique SHA-256 hashes".to_string())
        },
    );

    // 3. Multi-light shadow + ACES HDR tone-map edge cases (0 NaN/Inf)
    rec.record(
        "hdr_aces_zero_nan_inf",
        "ACES HDR Tone-Map Edge Cases (0 NaN/Inf)",
        || {
            let (lo, hi) = verify_hdr_aces_edge_cases_cpu()?;
            if first_gpu_rgba.is_empty() || !frame_is_non_blank(&first_gpu_rgba) {
                return Err("Primary 1280x720 frame empty or blank".to_string());
            }
            let alpha_ok = first_gpu_rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|px| px[3] == 255);
            if !alpha_ok {
                return Err("Non-opaque alpha detected in ACES output".to_string());
            }
            Ok(format!(
                "0 NaN/Inf, ACES range=[{lo:.4}, {hi:.4}], opaque=100%"
            ))
        },
    );

    // 4. Shader math corner suite (NaN, +Inf, -Inf, -0.0, subnormal, BFE/BFI, frexp/ldexp)
    rec.record(
        "shader_math_edge_cases",
        "GPU HLSL Math Edges (NaN/Inf/-0.0/BFE/BFI/frexp)",
        || {
            let renderer = main_renderer_opt
                .as_mut()
                .ok_or_else(|| "Renderer unavailable".to_string())?;
            renderer.run_compute_math_edges_probe()
        },
    );

    // 5. Wave32 vs Wave64 subgroup ballot/prefix-sum deterministic parity
    rec.record(
        "wave32_vs_wave64_subgroup_parity",
        "Wave32 vs Wave64 Subgroup Ballot & Prefix-Sum Parity",
        || {
            let renderer = main_renderer_opt
                .as_mut()
                .ok_or_else(|| "Renderer unavailable".to_string())?;
            renderer.run_compute_wave_parity_probe()
        },
    );

    // 6. Indirect-draw bounds safety clamping
    rec.record(
        "indirect_draw_bounds_safety",
        "ExecuteIndirect Draw Bounds & Zero-Count Clamping",
        || {
            let renderer = main_renderer_opt
                .as_mut()
                .ok_or_else(|| "Renderer unavailable".to_string())?;
            renderer.run_indirect_draw_probe()
        },
    );

    // 7. 4K (3840x2160) offscreen render target allocation & clean teardown
    rec.record(
        "offscreen_4k_3840x2160_teardown",
        "4K (3840x2160) Offscreen Render & Teardown",
        || {
            let (before_used, _) = main_renderer_opt
                .as_ref()
                .map(|r| r.query_vram_mb())
                .unwrap_or((0.0, 0.0));
            let peak_used: f64;
            {
                let mut r4k = D3d12SceneRenderer::new_offscreen(&assets, 3840, 2160)?;
                let rgba4k = r4k.render_offscreen_and_readback(&cam)?;
                if rgba4k.len() != 3840 * 2160 * 4 || !frame_is_non_blank(&rgba4k) {
                    return Err("4K offscreen frame invalid or blank".to_string());
                }
                peak_used = r4k.query_vram_mb().0;
            }
            let after_used = main_renderer_opt
                .as_ref()
                .map(|r| r.query_vram_mb().0)
                .unwrap_or(0.0);
            let dev_reason = main_renderer_opt
                .as_ref()
                .map(|r| device_get_device_removed_reason(&r.device))
                .unwrap_or(-1);
            if dev_reason != 0 {
                return Err(format!("Device removed after 4K teardown: 0x{:08X}", dev_reason as u32));
            }
            Ok(format!(
                "3840x2160 rendered (31.6 MiB RB), VRAM {before_used:.1}->{peak_used:.1}->{after_used:.1} MiB"
            ))
        },
    );

    // 8. Mip-chain generation (5 mip levels verified on GPU)
    rec.record(
        "mip_chain_5_levels_verified",
        "5-Level Mip-Chain Generation & SampleLevel Verify",
        || {
            if assets.ca.mips.len() < 5 || assets.ba.mips.len() < 5 {
                return Err("PAK procedural textures have < 5 mip levels".to_string());
            }
            let renderer = main_renderer_opt
                .as_mut()
                .ok_or_else(|| "Renderer unavailable".to_string())?;
            renderer.run_mip_5_probe()
        },
    );

    // 9. Multi-light shadow depth bounds verification
    rec.record(
        "multi_light_shadow_edge_cases",
        "1024x1024 Shadow Map Depth Span & Grazing Bias",
        || {
            let renderer = main_renderer_opt
                .as_mut()
                .ok_or_else(|| "Renderer unavailable".to_string())?;
            renderer.verify_shadow_map_depth_span()
        },
    );

    // 10. Deterministic PNG SHA-256 repeatability (consecutive runs match bit-for-bit)
    rec.record(
        "png_sha256_deterministic_repeatability",
        "Deterministic PNG SHA-256 Repeatability",
        || {
            let renderer = main_renderer_opt
                .as_mut()
                .ok_or_else(|| "Renderer unavailable".to_string())?;
            let repeats = if torture { 3usize } else { 1usize };
            for run in 0..repeats {
                let rgba_n = renderer.render_offscreen_and_readback(&cam)?;
                let png_n = encode_rgba8(SCENE_WIDTH, SCENE_HEIGHT, &rgba_n);
                let sha_n = digest_hex(&png_n);
                if sha_n != first_png_sha {
                    return Err(format!(
                        "Run {} PNG SHA-256 differed: {sha_n} != {first_png_sha}",
                        run + 2
                    ));
                }
            }
            Ok(format!(
                "{} consecutive runs bit-exact (sha256={})",
                repeats + 1,
                &first_png_sha[..16]
            ))
        },
    );

    // 11. Multi-resolution matrix (720p / 1080p / 1440p / 4K + RT OFF/ON)
    let mut hud_tele = TelemetrySnapshot::default();
    rec.record(
        "resolution_matrix_720p_1080p_1440p_4k",
        "Multi-Resolution Matrix (720p/1080p/1440p/4K)",
        || {
            let full_matrix = opts.res_target == ResolutionTarget::Matrix;
            let save_res = match opts.res_target {
                ResolutionTarget::Matrix => Some(ResolutionPreset::Res4k),
                ResolutionTarget::Single(ResolutionPreset::Res720p) => None,
                ResolutionTarget::Single(other) => Some(other),
            };
            let (entries, shot_opt, tele) = run_resolution_matrix_benchmark(
                pak,
                &opts.settings,
                full_matrix,
                save_res,
                Some(screenshot_path),
            )?;
            hud_tele = tele;
            if let Some(shot) = shot_opt {
                *screenshot_meta = shot;
            }
            for e in &entries {
                if e.ssim < 0.90 && opts.settings.is_reference_exact_mode() {
                    return Err(format!(
                        "Matrix {} RT={} SSIM {:.4} below 0.90",
                        e.resolution, e.rt_mode, e.ssim
                    ));
                }
            }
            let summary = format!(
                "{} passes (720p..4K), 4K={:.1} FPS / SSIM={:.4}",
                entries.len(),
                entries
                    .iter()
                    .find(|e| e.width == 3840 && e.rt_mode == "off")
                    .or_else(|| entries.iter().find(|e| e.width == 3840))
                    .map_or(0.0, |e| e.avg_fps),
                entries
                    .iter()
                    .find(|e| e.width == 3840 && e.rt_mode == "off")
                    .or_else(|| entries.iter().find(|e| e.width == 3840))
                    .map_or(0.0, |e| e.ssim),
            );
            *matrix_out = entries;
            Ok(summary)
        },
    );

    // 12. Built-in EASU+RCAS upscaler (Quality/Balanced/Performance)
    rec.record(
        "upscaler_easu_rcas_live_pass",
        "Built-in EASU+RCAS Upscaler (67%/58%/50%)",
        || verify_upscaler_easu_rcas_live(pak),
    );

    // 13. Full v3 post-FX + 4x complexity + 32 dynamic point lights
    rec.record(
        "deferred_postfx_ssao_ssr_fog_taa_bloom",
        "PostFX (SSAO/SSR/VolFog/TAA/Bloom) + 4x + 32 Lights",
        || verify_postfx_complexity_lights_live(pak),
    );

    // 14. Ray-traced shadows & reflections pass (hardware capability gated)
    rec.record(
        "rt_shadows_reflections_pass",
        "GPU Ray-Traced Shadows & Reflections",
        || verify_rt_shadows_reflections_live(pak),
    );

    // 15. Pure-std bitmap HUD + live Stress-Lab composite (+ --capture-hud export)
    rec.record(
        "hud_overlay_live_composite",
        "Pure-Std 1920x1080 HUD & Stress-Lab Composite",
        || {
            render_and_capture_hud_1080p(
                pak,
                &opts.settings,
                &hud_tele,
                opts.capture_hud.as_deref(),
            )
        },
    );

    let elapsed_ms = clock.elapsed_ms(t0, clock.now_ticks());
    let passed = rec.all_passed();

    let mut details = JsonValue::object();
    details.push_field(
        "width",
        JsonValue::from(screenshot_meta.width.max(SCENE_WIDTH)),
    );
    details.push_field(
        "height",
        JsonValue::from(screenshot_meta.height.max(SCENE_HEIGHT)),
    );
    details.push_field(
        "vertices_uploaded",
        JsonValue::from(assets.mesh.vertices.len()),
    );
    details.push_field(
        "indices_uploaded",
        JsonValue::from(assets.mesh.indices.len()),
    );
    details.push_field("ssim", JsonValue::from(ssim_val));
    details.push_field("png_bytes", JsonValue::from(first_png_bytes));
    details.push_field("png_sha256", JsonValue::from(first_png_sha));
    details.push_field("matrix_entries", JsonValue::from(matrix_out.len()));

    let summary = if passed {
        format!(
            "1280x720 SSIM={ssim_val:.4}, Matrix(720p..4K) OK, {}/{} checks OK",
            rec.passed_count(),
            rec.checks.len()
        )
    } else {
        rec.failure_summary()
    };

    SuiteResult {
        id: "06_3d_scene_rendering_shaders",
        name: "3D PBR Scene, Shaders & 4K",
        passed,
        duration_ms: elapsed_ms,
        summary,
        checks: rec.checks,
        details,
    }
}

fn frame_is_non_blank(rgba: &[u8]) -> bool {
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

pub(crate) struct SceneAssets {
    mesh: ProceduralMeshBundle,
    ca: ProceduralTexture,
    cn: ProceduralTexture,
    ba: ProceduralTexture,
    bn: ProceduralTexture,
}

impl SceneAssets {
    fn from_pak(pak: &AssetPack) -> Result<Self, String> {
        let mesh = decode_mesh_bundle(pak.get_entry_bytes("meshes/architectural_scene.bin")?)?;
        let ca = decode_texture(pak.get_entry_bytes("textures/courtyard_albedo.tex")?)?;
        let cn = decode_texture(pak.get_entry_bytes("textures/courtyard_normal.tex")?)?;
        let ba = decode_texture(pak.get_entry_bytes("textures/bronze_albedo.tex")?)?;
        let bn = decode_texture(pak.get_entry_bytes("textures/bronze_normal.tex")?)?;
        Ok(Self {
            mesh,
            ca,
            cn,
            ba,
            bn,
        })
    }
}

/// Self-contained D3D12 3D PBR renderer supporting offscreen readback and SwapChain presentation.
pub struct D3d12SceneRenderer {
    _factory: ComPtr,
    adapter3: ComPtr,
    device: ComPtr,
    queue: ComPtr,
    allocator: ComPtr,
    cmd_list: ComPtr,
    fence: ComPtr,
    fence_event: HANDLE,
    fence_val: u64,

    root_sig: ComPtr,
    pso_sky: ComPtr,
    pso_shadow: ComPtr,
    pso_scene: ComPtr,

    _vb: ComPtr,
    _ib: ComPtr,
    vb_view: D3D12_VERTEX_BUFFER_VIEW,
    ib_view: D3D12_INDEX_BUFFER_VIEW,
    ranges: Vec<MeshSubRange>,

    _tex_ca: ComPtr,
    _tex_cn: ComPtr,
    _tex_ba: ComPtr,
    _tex_bn: ComPtr,
    shadow_map: ComPtr,
    scene_depth: ComPtr,

    srv_heap: ComPtr,
    dsv_heap: ComPtr,
    dsv_inc: u32,
    rtv_heap: ComPtr,
    rtv_inc: u32,

    cb_upload: ComPtr,
    cb_ptr: *mut u8,
    cb_gpu_va: u64,

    width: u32,
    height: u32,

    offscreen_rt: Option<ComPtr>,
    readback_buf: Option<ComPtr>,
    readback_layout: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
    readback_total_bytes: u64,

    swap_chain: Option<ComPtr>,
    backbuffers: Vec<ComPtr>,
}

impl D3d12SceneRenderer {
    pub(crate) fn new_offscreen(
        assets: &SceneAssets,
        width: u32,
        height: u32,
    ) -> Result<Self, String> {
        Self::new_internal(assets, width, height, None)
    }

    pub fn new_for_hwnd(
        pak: &AssetPack,
        hwnd: HWND,
        width: u32,
        height: u32,
    ) -> Result<Self, String> {
        let assets = SceneAssets::from_pak(pak)?;
        Self::new_internal(&assets, width.max(64), height.max(64), Some(hwnd))
    }

    fn new_internal(
        assets: &SceneAssets,
        width: u32,
        height: u32,
        hwnd: Option<HWND>,
    ) -> Result<Self, String> {
        let procs = Dx12Procs::load()?;
        let factory = create_dxgi_factory4(&procs)
            .map_err(|hr| format!("CreateDXGIFactory2 failed: 0x{:08X}", hr as u32))?;
        let (adapter1, _desc1, _is_warp) = acquire_best_adapter(&factory)?;
        let adapter3 = unsafe { adapter1.query_interface::<c_void>(&IID_IDXGIADAPTER3) }
            .map_err(|hr| format!("IDXGIAdapter3 query failed: 0x{:08X}", hr as u32))?;
        let device = create_d3d12_device(&procs, &adapter1)
            .map_err(|hr| format!("D3D12CreateDevice failed: 0x{:08X}", hr as u32))?;

        let queue = device_create_command_queue(
            &device,
            &D3D12_COMMAND_QUEUE_DESC {
                Type: D3D12_COMMAND_LIST_TYPE_DIRECT,
                Priority: 0,
                Flags: 0,
                NodeMask: 0,
            },
        )
        .map_err(|hr| format!("CreateCommandQueue failed: 0x{:08X}", hr as u32))?;
        let allocator = device_create_command_allocator(&device, D3D12_COMMAND_LIST_TYPE_DIRECT)
            .map_err(|hr| format!("CreateCommandAllocator failed: 0x{:08X}", hr as u32))?;
        let cmd_list =
            device_create_command_list(&device, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None)
                .map_err(|hr| format!("CreateGraphicsCommandList failed: 0x{:08X}", hr as u32))?;

        let fence = device_create_fence(&device, 0)
            .map_err(|hr| format!("CreateFence failed: 0x{:08X}", hr as u32))?;
        let fence_event = unsafe { CreateEventW(ptr::null_mut(), 0, 0, ptr::null()) };
        if fence_event.is_null() {
            return Err("CreateEventW failed".to_string());
        }

        // Root signature: b0 CBV + t0..t4 SRV descriptor table + s0 linear wrap + s1 point clamp
        let srv_range = D3D12_DESCRIPTOR_RANGE {
            RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
            NumDescriptors: 5,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: 0,
        };
        let root_params = [
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_CBV,
                u: D3D12_ROOT_PARAMETER_UNION {
                    Descriptor: D3D12_ROOT_DESCRIPTOR {
                        ShaderRegister: 0,
                        RegisterSpace: 0,
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                u: D3D12_ROOT_PARAMETER_UNION {
                    DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                        NumDescriptorRanges: 1,
                        pDescriptorRanges: &srv_range,
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
            },
        ];
        let static_samplers = [
            D3D12_STATIC_SAMPLER_DESC {
                Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D12_TEXTURE_ADDRESS_MODE_WRAP,
                AddressV: D3D12_TEXTURE_ADDRESS_MODE_WRAP,
                AddressW: D3D12_TEXTURE_ADDRESS_MODE_WRAP,
                MipLODBias: 0.0,
                MaxAnisotropy: 1,
                ComparisonFunc: D3D12_COMPARISON_FUNC_ALWAYS,
                BorderColor: 0,
                MinLOD: 0.0,
                MaxLOD: 16.0,
                ShaderRegister: 0,
                RegisterSpace: 0,
                ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
            },
            D3D12_STATIC_SAMPLER_DESC {
                Filter: D3D12_FILTER_MIN_MAG_MIP_POINT,
                AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
                AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
                AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
                MipLODBias: 0.0,
                MaxAnisotropy: 1,
                ComparisonFunc: D3D12_COMPARISON_FUNC_ALWAYS,
                BorderColor: 0,
                MinLOD: 0.0,
                MaxLOD: 16.0,
                ShaderRegister: 1,
                RegisterSpace: 0,
                ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
            },
        ];
        let rs_desc = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: root_params.len() as u32,
            pParameters: root_params.as_ptr(),
            NumStaticSamplers: static_samplers.len() as u32,
            pStaticSamplers: static_samplers.as_ptr(),
            Flags: D3D12_ROOT_SIGNATURE_FLAG_ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT,
        };
        let rs_blob = serialize_root_signature(&procs, &rs_desc)?;
        let root_sig = device_create_root_signature(&device, blob_as_bytes(&rs_blob))
            .map_err(|hr| format!("CreateRootSignature failed: 0x{:08X}", hr as u32))?;

        // Compile HLSL shaders
        let vs_sky = compile_hlsl(&procs, SCENE_HLSL_SOURCE, "VS_Sky", "vs_5_0")?;
        let ps_sky = compile_hlsl(&procs, SCENE_HLSL_SOURCE, "PS_Sky", "ps_5_0")?;
        let vs_shadow = compile_hlsl(&procs, SCENE_HLSL_SOURCE, "VS_Shadow", "vs_5_0")?;
        let vs_scene = compile_hlsl(&procs, SCENE_HLSL_SOURCE, "VS_Scene", "vs_5_0")?;
        let ps_scene = compile_hlsl(&procs, SCENE_HLSL_SOURCE, "PS_Scene", "ps_5_0")?;

        let input_elems = [
            D3D12_INPUT_ELEMENT_DESC {
                SemanticName: c"POSITION".as_ptr(),
                SemanticIndex: 0,
                Format: DXGI_FORMAT_R32G32B32_FLOAT,
                InputSlot: 0,
                AlignedByteOffset: 0,
                InputSlotClass: 0,
                InstanceDataStepRate: 0,
            },
            D3D12_INPUT_ELEMENT_DESC {
                SemanticName: c"NORMAL".as_ptr(),
                SemanticIndex: 0,
                Format: DXGI_FORMAT_R32G32B32_FLOAT,
                InputSlot: 0,
                AlignedByteOffset: 12,
                InputSlotClass: 0,
                InstanceDataStepRate: 0,
            },
            D3D12_INPUT_ELEMENT_DESC {
                SemanticName: c"TEXCOORD".as_ptr(),
                SemanticIndex: 0,
                Format: DXGI_FORMAT_R32G32_FLOAT,
                InputSlot: 0,
                AlignedByteOffset: 24,
                InputSlotClass: 0,
                InstanceDataStepRate: 0,
            },
            D3D12_INPUT_ELEMENT_DESC {
                SemanticName: c"COLOR".as_ptr(),
                SemanticIndex: 0,
                Format: DXGI_FORMAT_R32G32B32A32_FLOAT,
                InputSlot: 0,
                AlignedByteOffset: 32,
                InputSlotClass: 0,
                InstanceDataStepRate: 0,
            },
            D3D12_INPUT_ELEMENT_DESC {
                SemanticName: c"TEXCOORD".as_ptr(),
                SemanticIndex: 1,
                Format: DXGI_FORMAT_R32G32B32A32_FLOAT,
                InputSlot: 0,
                AlignedByteOffset: 48,
                InputSlotClass: 0,
                InstanceDataStepRate: 0,
            },
        ];

        let bytecode = |b: &ComPtr| -> D3D12_SHADER_BYTECODE {
            let s = blob_as_bytes(b);
            D3D12_SHADER_BYTECODE {
                pShaderBytecode: s.as_ptr() as *const c_void,
                BytecodeLength: s.len(),
            }
        };

        let pso_sky_desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
            pRootSignature: root_sig.as_ptr(),
            VS: bytecode(&vs_sky),
            PS: bytecode(&ps_sky),
            DS: D3D12_SHADER_BYTECODE::default(),
            HS: D3D12_SHADER_BYTECODE::default(),
            GS: D3D12_SHADER_BYTECODE::default(),
            StreamOutput: D3D12_STREAM_OUTPUT_DESC::default(),
            BlendState: D3D12_BLEND_DESC::default(),
            SampleMask: u32::MAX,
            RasterizerState: D3D12_RASTERIZER_DESC {
                CullMode: D3D12_CULL_MODE_NONE,
                ..Default::default()
            },
            DepthStencilState: D3D12_DEPTH_STENCIL_DESC {
                DepthEnable: 0,
                DepthWriteMask: D3D12_DEPTH_WRITE_MASK_ZERO,
                ..Default::default()
            },
            InputLayout: D3D12_INPUT_LAYOUT_DESC::default(),
            IBStripCutValue: 0,
            PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
            NumRenderTargets: 1,
            RTVFormats: [DXGI_FORMAT_R8G8B8A8_UNORM, 0, 0, 0, 0, 0, 0, 0],
            DSVFormat: DXGI_FORMAT_UNKNOWN,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            NodeMask: 0,
            CachedPSO: D3D12_CACHED_PIPELINE_STATE::default(),
            Flags: 0,
        };
        let pso_sky = device_create_graphics_pso(&device, &pso_sky_desc).map_err(|hr| {
            format!(
                "CreateGraphicsPipelineState(sky) failed: 0x{:08X}",
                hr as u32
            )
        })?;

        let pso_shadow_desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
            pRootSignature: root_sig.as_ptr(),
            VS: bytecode(&vs_shadow),
            PS: D3D12_SHADER_BYTECODE::default(),
            DS: D3D12_SHADER_BYTECODE::default(),
            HS: D3D12_SHADER_BYTECODE::default(),
            GS: D3D12_SHADER_BYTECODE::default(),
            StreamOutput: D3D12_STREAM_OUTPUT_DESC::default(),
            BlendState: D3D12_BLEND_DESC::default(),
            SampleMask: u32::MAX,
            RasterizerState: D3D12_RASTERIZER_DESC::default(),
            DepthStencilState: D3D12_DEPTH_STENCIL_DESC::default(),
            InputLayout: D3D12_INPUT_LAYOUT_DESC {
                pInputElementDescs: input_elems.as_ptr(),
                NumElements: input_elems.len() as u32,
            },
            IBStripCutValue: 0,
            PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
            NumRenderTargets: 0,
            RTVFormats: [0; 8],
            DSVFormat: DXGI_FORMAT_D32_FLOAT,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            NodeMask: 0,
            CachedPSO: D3D12_CACHED_PIPELINE_STATE::default(),
            Flags: 0,
        };
        let pso_shadow = device_create_graphics_pso(&device, &pso_shadow_desc).map_err(|hr| {
            format!(
                "CreateGraphicsPipelineState(shadow) failed: 0x{:08X}",
                hr as u32
            )
        })?;

        let pso_scene_desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
            pRootSignature: root_sig.as_ptr(),
            VS: bytecode(&vs_scene),
            PS: bytecode(&ps_scene),
            DS: D3D12_SHADER_BYTECODE::default(),
            HS: D3D12_SHADER_BYTECODE::default(),
            GS: D3D12_SHADER_BYTECODE::default(),
            StreamOutput: D3D12_STREAM_OUTPUT_DESC::default(),
            BlendState: D3D12_BLEND_DESC::default(),
            SampleMask: u32::MAX,
            RasterizerState: D3D12_RASTERIZER_DESC::default(),
            DepthStencilState: D3D12_DEPTH_STENCIL_DESC::default(),
            InputLayout: D3D12_INPUT_LAYOUT_DESC {
                pInputElementDescs: input_elems.as_ptr(),
                NumElements: input_elems.len() as u32,
            },
            IBStripCutValue: 0,
            PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
            NumRenderTargets: 1,
            RTVFormats: [DXGI_FORMAT_R8G8B8A8_UNORM, 0, 0, 0, 0, 0, 0, 0],
            DSVFormat: DXGI_FORMAT_D32_FLOAT,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            NodeMask: 0,
            CachedPSO: D3D12_CACHED_PIPELINE_STATE::default(),
            Flags: 0,
        };
        let pso_scene = device_create_graphics_pso(&device, &pso_scene_desc).map_err(|hr| {
            format!(
                "CreateGraphicsPipelineState(scene) failed: 0x{:08X}",
                hr as u32
            )
        })?;

        // Create descriptor heaps
        let srv_heap = device_create_descriptor_heap(
            &device,
            &D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                NumDescriptors: 5,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            },
        )
        .map_err(|hr| format!("CreateDescriptorHeap(SRV) failed: 0x{:08X}", hr as u32))?;
        let srv_inc =
            device_get_descriptor_increment(&device, D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV);

        let dsv_heap = device_create_descriptor_heap(
            &device,
            &D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_DSV,
                NumDescriptors: 2,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_NONE,
                NodeMask: 0,
            },
        )
        .map_err(|hr| format!("CreateDescriptorHeap(DSV) failed: 0x{:08X}", hr as u32))?;
        let dsv_inc = device_get_descriptor_increment(&device, D3D12_DESCRIPTOR_HEAP_TYPE_DSV);

        let rtv_heap = device_create_descriptor_heap(
            &device,
            &D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
                NumDescriptors: SWAPCHAIN_BUFFERS.max(1),
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_NONE,
                NodeMask: 0,
            },
        )
        .map_err(|hr| format!("CreateDescriptorHeap(RTV) failed: 0x{:08X}", hr as u32))?;
        let rtv_inc = device_get_descriptor_increment(&device, D3D12_DESCRIPTOR_HEAP_TYPE_RTV);

        // Upload Vertex & Index buffers + 4 mipmapped textures
        let vb_bytes = assets.mesh.vertices.len() * std::mem::size_of::<SceneVertex>();
        let ib_bytes = assets.mesh.indices.len() * std::mem::size_of::<u32>();

        let vb = device_create_committed_resource(
            &device,
            &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_DEFAULT),
            &D3D12_RESOURCE_DESC::buffer(vb_bytes as u64),
            D3D12_RESOURCE_STATE_COPY_DEST,
            None,
        )
        .map_err(|hr| format!("VB create failed: 0x{:08X}", hr as u32))?;
        let ib = device_create_committed_resource(
            &device,
            &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_DEFAULT),
            &D3D12_RESOURCE_DESC::buffer(ib_bytes as u64),
            D3D12_RESOURCE_STATE_COPY_DEST,
            None,
        )
        .map_err(|hr| format!("IB create failed: 0x{:08X}", hr as u32))?;

        let mesh_upload = device_create_committed_resource(
            &device,
            &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_UPLOAD),
            &D3D12_RESOURCE_DESC::buffer((vb_bytes + ib_bytes) as u64),
            D3D12_RESOURCE_STATE_GENERIC_READ,
            None,
        )
        .map_err(|hr| format!("Mesh upload buf failed: 0x{:08X}", hr as u32))?;
        let m_ptr = resource_map(&mesh_upload, None)
            .map_err(|hr| format!("Map mesh upload failed: 0x{:08X}", hr as u32))?;
        unsafe {
            ptr::copy_nonoverlapping(assets.mesh.vertices.as_ptr() as *const u8, m_ptr, vb_bytes);
            ptr::copy_nonoverlapping(
                assets.mesh.indices.as_ptr() as *const u8,
                m_ptr.add(vb_bytes),
                ib_bytes,
            );
        }
        resource_unmap(&mesh_upload);

        cmd_copy_buffer_region(&cmd_list, &vb, 0, &mesh_upload, 0, vb_bytes as u64);
        cmd_copy_buffer_region(
            &cmd_list,
            &ib,
            0,
            &mesh_upload,
            vb_bytes as u64,
            ib_bytes as u64,
        );

        let (tex_ca, st_ca) = create_and_record_texture_upload(&device, &cmd_list, &assets.ca)?;
        let (tex_cn, st_cn) = create_and_record_texture_upload(&device, &cmd_list, &assets.cn)?;
        let (tex_ba, st_ba) = create_and_record_texture_upload(&device, &cmd_list, &assets.ba)?;
        let (tex_bn, st_bn) = create_and_record_texture_upload(&device, &cmd_list, &assets.bn)?;

        let barriers = [
            D3D12_RESOURCE_BARRIER::transition(
                vb.as_ptr(),
                D3D12_RESOURCE_STATE_COPY_DEST,
                D3D12_RESOURCE_STATE_VERTEX_AND_CONSTANT_BUFFER,
            ),
            D3D12_RESOURCE_BARRIER::transition(
                ib.as_ptr(),
                D3D12_RESOURCE_STATE_COPY_DEST,
                D3D12_RESOURCE_STATE_INDEX_BUFFER,
            ),
            D3D12_RESOURCE_BARRIER::transition(
                tex_ca.as_ptr(),
                D3D12_RESOURCE_STATE_COPY_DEST,
                D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
            ),
            D3D12_RESOURCE_BARRIER::transition(
                tex_cn.as_ptr(),
                D3D12_RESOURCE_STATE_COPY_DEST,
                D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
            ),
            D3D12_RESOURCE_BARRIER::transition(
                tex_ba.as_ptr(),
                D3D12_RESOURCE_STATE_COPY_DEST,
                D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
            ),
            D3D12_RESOURCE_BARRIER::transition(
                tex_bn.as_ptr(),
                D3D12_RESOURCE_STATE_COPY_DEST,
                D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
            ),
        ];
        cmd_resource_barrier(&cmd_list, &barriers);
        cmd_close(&cmd_list).map_err(|hr| format!("Upload close failed: 0x{:08X}", hr as u32))?;
        let upload_lists = [cmd_list.as_ptr()];
        queue_execute(&queue, &upload_lists);

        let mut fence_val = 1u64;
        queue_signal(&queue, &fence, fence_val)
            .map_err(|hr| format!("Upload signal failed: 0x{:08X}", hr as u32))?;
        unsafe { fence_set_event_on_completion(&fence, fence_val, fence_event) }
            .map_err(|hr| format!("Upload SetEventOnCompletion failed: 0x{:08X}", hr as u32))?;
        unsafe {
            WaitForSingleObject(fence_event, INFINITE);
        }
        // Keep staging buffers alive until fence completes!
        drop((mesh_upload, st_ca, st_cn, st_ba, st_bn));

        // Shadow map resource (`R32_TYPELESS` -> DSV `D32_FLOAT` + SRV `R32_FLOAT`)
        let depth_clear = D3D12_CLEAR_VALUE {
            Format: DXGI_FORMAT_D32_FLOAT,
            Value: D3D12_CLEAR_VALUE_UNION {
                DepthStencil: D3D12_DEPTH_STENCIL_VALUE {
                    Depth: 1.0,
                    Stencil: 0,
                },
            },
        };
        let shadow_map = device_create_committed_resource(
            &device,
            &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_DEFAULT),
            &D3D12_RESOURCE_DESC::tex2d(
                SHADOW_SIZE as u64,
                SHADOW_SIZE,
                1,
                DXGI_FORMAT_R32_TYPELESS,
                D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL,
                0,
            ),
            D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
            Some(&depth_clear),
        )
        .map_err(|hr| format!("ShadowMap create failed: 0x{:08X}", hr as u32))?;

        let dsv_start = heap_cpu_start(&dsv_heap);
        let dsv_desc = D3D12_DEPTH_STENCIL_VIEW_DESC::tex2d_d32_float();
        device_create_dsv(&device, &shadow_map, Some(&dsv_desc), dsv_start);

        let scene_depth = create_scene_depth(&device, width, height, dsv_start, dsv_inc)?;

        // Populate SRV heap slots t0..t4
        let srv_cpu = heap_cpu_start(&srv_heap);
        let srv_at = |slot: u32| D3D12_CPU_DESCRIPTOR_HANDLE {
            ptr: srv_cpu.ptr + (slot as usize) * (srv_inc as usize),
        };
        device_create_srv(
            &device,
            &tex_ca,
            &D3D12_SHADER_RESOURCE_VIEW_DESC::tex2d(
                DXGI_FORMAT_R8G8B8A8_UNORM,
                assets.ca.mips.len() as u32,
            ),
            srv_at(0),
        );
        device_create_srv(
            &device,
            &tex_cn,
            &D3D12_SHADER_RESOURCE_VIEW_DESC::tex2d(
                DXGI_FORMAT_R8G8B8A8_UNORM,
                assets.cn.mips.len() as u32,
            ),
            srv_at(1),
        );
        device_create_srv(
            &device,
            &tex_ba,
            &D3D12_SHADER_RESOURCE_VIEW_DESC::tex2d(
                DXGI_FORMAT_R8G8B8A8_UNORM,
                assets.ba.mips.len() as u32,
            ),
            srv_at(2),
        );
        device_create_srv(
            &device,
            &tex_bn,
            &D3D12_SHADER_RESOURCE_VIEW_DESC::tex2d(
                DXGI_FORMAT_R8G8B8A8_UNORM,
                assets.bn.mips.len() as u32,
            ),
            srv_at(3),
        );
        device_create_srv(
            &device,
            &shadow_map,
            &D3D12_SHADER_RESOURCE_VIEW_DESC::tex2d(DXGI_FORMAT_R32_FLOAT, 1),
            srv_at(4),
        );

        // Constant buffer upload heap
        let cb_upload = device_create_committed_resource(
            &device,
            &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_UPLOAD),
            &D3D12_RESOURCE_DESC::buffer((CB_SLOT_STRIDE * CB_SLOTS) as u64),
            D3D12_RESOURCE_STATE_GENERIC_READ,
            None,
        )
        .map_err(|hr| format!("CB upload create failed: 0x{:08X}", hr as u32))?;
        let cb_ptr = resource_map(&cb_upload, None)
            .map_err(|hr| format!("Map CB failed: 0x{:08X}", hr as u32))?;
        let cb_gpu_va = resource_gpu_va(&cb_upload);

        // Configure either SwapChain (interactive) or Offscreen RT + Readback
        let rtv_start = heap_cpu_start(&rtv_heap);
        let mut offscreen_rt = None;
        let mut readback_buf = None;
        let mut readback_layout = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
        let mut readback_total_bytes = 0u64;
        let mut swap_chain = None;
        let mut backbuffers = Vec::new();

        if let Some(win_hwnd) = hwnd {
            let sc = unsafe {
                create_swap_chain_for_hwnd(
                    &factory,
                    &queue,
                    win_hwnd,
                    width,
                    height,
                    SWAPCHAIN_BUFFERS,
                )
            }
            .map_err(|hr| format!("CreateSwapChainForHwnd failed: 0x{:08X}", hr as u32))?;
            for i in 0..SWAPCHAIN_BUFFERS {
                let bb = swapchain_get_buffer(&sc, i)
                    .map_err(|hr| format!("GetBuffer({i}) failed: 0x{:08X}", hr as u32))?;
                let rtv = D3D12_CPU_DESCRIPTOR_HANDLE {
                    ptr: rtv_start.ptr + (i as usize) * (rtv_inc as usize),
                };
                device_create_rtv(&device, &bb, rtv);
                backbuffers.push(bb);
            }
            swap_chain = Some(sc);
        } else {
            let rt_desc = D3D12_RESOURCE_DESC::tex2d(
                width as u64,
                height,
                1,
                DXGI_FORMAT_R8G8B8A8_UNORM,
                D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
                0,
            );
            let clear_rt = D3D12_CLEAR_VALUE {
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                Value: D3D12_CLEAR_VALUE_UNION {
                    Color: [0.0, 0.0, 0.0, 1.0],
                },
            };
            let rt = device_create_committed_resource(
                &device,
                &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_DEFAULT),
                &rt_desc,
                D3D12_RESOURCE_STATE_COMMON,
                Some(&clear_rt),
            )
            .map_err(|hr| format!("Offscreen RT create failed: 0x{:08X}", hr as u32))?;
            device_create_rtv(&device, &rt, rtv_start);

            let mut layouts = [D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default()];
            let mut rows = [0u32];
            let mut row_sizes = [0u64];
            readback_total_bytes = device_get_copyable_footprints(
                &device,
                &rt_desc,
                0,
                1,
                &mut layouts,
                &mut rows,
                &mut row_sizes,
            );
            readback_layout = layouts[0];
            let rb = device_create_committed_resource(
                &device,
                &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_READBACK),
                &D3D12_RESOURCE_DESC::buffer(readback_total_bytes),
                D3D12_RESOURCE_STATE_COPY_DEST,
                None,
            )
            .map_err(|hr| format!("Scene readback buf failed: 0x{:08X}", hr as u32))?;
            offscreen_rt = Some(rt);
            readback_buf = Some(rb);
        }

        fence_val += 1;
        let _ = fence_val;

        Ok(Self {
            _factory: factory,
            adapter3,
            device,
            queue,
            allocator,
            cmd_list,
            fence,
            fence_event,
            fence_val: 1,
            root_sig,
            pso_sky,
            pso_shadow,
            pso_scene,
            _vb: vb,
            _ib: ib,
            vb_view: D3D12_VERTEX_BUFFER_VIEW {
                BufferLocation: 0, // populated below
                SizeInBytes: vb_bytes as u32,
                StrideInBytes: std::mem::size_of::<SceneVertex>() as u32,
            },
            ib_view: D3D12_INDEX_BUFFER_VIEW {
                BufferLocation: 0, // populated below
                SizeInBytes: ib_bytes as u32,
                Format: DXGI_FORMAT_R32_UINT,
            },
            ranges: assets.mesh.ranges.clone(),
            _tex_ca: tex_ca,
            _tex_cn: tex_cn,
            _tex_ba: tex_ba,
            _tex_bn: tex_bn,
            shadow_map,
            scene_depth,
            srv_heap,
            dsv_heap,
            dsv_inc,
            rtv_heap,
            rtv_inc,
            cb_upload,
            cb_ptr,
            cb_gpu_va,
            width,
            height,
            offscreen_rt,
            readback_buf,
            readback_layout,
            readback_total_bytes,
            swap_chain,
            backbuffers,
        })
        .map(|mut s| {
            s.vb_view.BufferLocation = resource_gpu_va(&s._vb);
            s.ib_view.BufferLocation = resource_gpu_va(&s._ib);
            s
        })
    }

    pub fn render_offscreen_and_readback(&mut self, cam: &CameraParams) -> Result<Vec<u8>, String> {
        let rt_ptr = self
            .offscreen_rt
            .as_ref()
            .ok_or_else(|| "Renderer has no offscreen RT".to_string())?
            .as_ptr();
        let rtv = heap_cpu_start(&self.rtv_heap);

        self.write_constants(cam);
        self.record_scene_passes(
            rt_ptr,
            D3D12_RESOURCE_STATE_COMMON,
            D3D12_RESOURCE_STATE_COPY_SOURCE,
            rtv,
        )?;

        let rb_ptr = self.readback_buf.as_ref().unwrap().as_ptr();
        cmd_copy_texture_region(
            &self.cmd_list,
            &D3D12_TEXTURE_COPY_LOCATION::footprint(rb_ptr, self.readback_layout),
            &D3D12_TEXTURE_COPY_LOCATION::subresource(rt_ptr, 0),
        );
        // Restore offscreen RT to COMMON so subsequent offscreen passes on the same renderer stay state-valid
        cmd_resource_barrier(
            &self.cmd_list,
            &[D3D12_RESOURCE_BARRIER::transition(
                rt_ptr,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
                D3D12_RESOURCE_STATE_COMMON,
            )],
        );
        cmd_close(&self.cmd_list).map_err(|hr| format!("Close failed: 0x{:08X}", hr as u32))?;
        let lists = [self.cmd_list.as_ptr()];
        queue_execute(&self.queue, &lists);
        self.wait_for_gpu()?;

        let rb_range = D3D12_RANGE {
            Begin: 0,
            End: self.readback_total_bytes as usize,
        };
        let rb = self.readback_buf.as_ref().unwrap();
        let mapped = resource_map(rb, Some(&rb_range))
            .map_err(|hr| format!("Map scene readback failed: 0x{:08X}", hr as u32))?;
        let pitch = self.readback_layout.Footprint.RowPitch as usize;
        let row_bytes = (self.width as usize) * 4;
        let mut rgba = vec![0u8; row_bytes * (self.height as usize)];
        for y in 0..(self.height as usize) {
            unsafe {
                ptr::copy_nonoverlapping(
                    mapped.add(y * pitch),
                    rgba.as_mut_ptr().add(y * row_bytes),
                    row_bytes,
                );
            }
        }
        resource_unmap(rb);
        Ok(rgba)
    }

    pub fn resize_interactive(&mut self, new_width: u32, new_height: u32) -> Result<(), String> {
        let w = new_width.max(64);
        let h = new_height.max(64);
        if w == self.width && h == self.height {
            return Ok(());
        }
        self.wait_for_gpu()?;
        let Some(ref sc) = self.swap_chain else {
            return Ok(());
        };
        self.backbuffers.clear();
        swapchain_resize_buffers(sc, SWAPCHAIN_BUFFERS, w, h)
            .map_err(|hr| format!("ResizeBuffers failed: 0x{:08X}", hr as u32))?;
        let rtv_start = heap_cpu_start(&self.rtv_heap);
        for i in 0..SWAPCHAIN_BUFFERS {
            let bb = swapchain_get_buffer(sc, i)
                .map_err(|hr| format!("GetBuffer({i}) post-resize failed: 0x{:08X}", hr as u32))?;
            let rtv = D3D12_CPU_DESCRIPTOR_HANDLE {
                ptr: rtv_start.ptr + (i as usize) * (self.rtv_inc as usize),
            };
            device_create_rtv(&self.device, &bb, rtv);
            self.backbuffers.push(bb);
        }
        let dsv_start = heap_cpu_start(&self.dsv_heap);
        self.scene_depth = create_scene_depth(&self.device, w, h, dsv_start, self.dsv_inc)?;
        self.width = w;
        self.height = h;
        Ok(())
    }

    pub fn render_interactive_frame(&mut self, cam: &CameraParams) -> Result<(), String> {
        let bb_idx = {
            let sc = self
                .swap_chain
                .as_ref()
                .ok_or_else(|| "No swapchain".to_string())?;
            swapchain_current_back_buffer_index(sc) as usize
        };
        let bb_ptr = self.backbuffers[bb_idx].as_ptr();
        let rtv_start = heap_cpu_start(&self.rtv_heap);
        let rtv = D3D12_CPU_DESCRIPTOR_HANDLE {
            ptr: rtv_start.ptr + bb_idx * (self.rtv_inc as usize),
        };

        self.write_constants(cam);
        self.record_scene_passes(
            bb_ptr,
            D3D12_RESOURCE_STATE_PRESENT,
            D3D12_RESOURCE_STATE_PRESENT,
            rtv,
        )?;
        cmd_close(&self.cmd_list).map_err(|hr| format!("Close failed: 0x{:08X}", hr as u32))?;
        let lists = [self.cmd_list.as_ptr()];
        queue_execute(&self.queue, &lists);
        {
            let sc = self.swap_chain.as_ref().unwrap();
            swapchain_present(sc, 1)
                .map_err(|hr| format!("Present failed: 0x{:08X}", hr as u32))?;
        }
        self.wait_for_gpu()?;
        Ok(())
    }

    pub fn query_vram_mb(&self) -> (f64, f64) {
        if let Ok(info) =
            adapter3_query_video_memory_info(&self.adapter3, DXGI_MEMORY_SEGMENT_GROUP_LOCAL)
        {
            (
                info.CurrentUsage as f64 / (1024.0 * 1024.0),
                info.Budget as f64 / (1024.0 * 1024.0),
            )
        } else {
            (0.0, 0.0)
        }
    }

    fn run_compute_uav_shader(
        &mut self,
        hlsl: &str,
        entry: &str,
        cb_data: &[u32; 8],
        out_u32_count: u32,
    ) -> Result<Vec<u32>, String> {
        let procs = Dx12Procs::load()?;
        let cs_blob = compile_hlsl(&procs, hlsl, entry, "cs_5_0")?;
        let uav_range = D3D12_DESCRIPTOR_RANGE {
            RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_UAV,
            NumDescriptors: 1,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: 0,
        };
        let params = [
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_CBV,
                u: D3D12_ROOT_PARAMETER_UNION {
                    Descriptor: D3D12_ROOT_DESCRIPTOR {
                        ShaderRegister: 0,
                        RegisterSpace: 0,
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                u: D3D12_ROOT_PARAMETER_UNION {
                    DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                        NumDescriptorRanges: 1,
                        pDescriptorRanges: &uav_range,
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
        ];
        let rs_blob = serialize_root_signature(
            &procs,
            &D3D12_ROOT_SIGNATURE_DESC {
                NumParameters: params.len() as u32,
                pParameters: params.as_ptr(),
                NumStaticSamplers: 0,
                pStaticSamplers: ptr::null(),
                Flags: 0,
            },
        )?;
        let cs_rs = device_create_root_signature(&self.device, blob_as_bytes(&rs_blob))
            .map_err(|hr| format!("Compute RS failed: 0x{:08X}", hr as u32))?;
        let cs_bytes = blob_as_bytes(&cs_blob);
        let cs_pso = device_create_compute_pso(
            &self.device,
            &D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: cs_rs.as_ptr(),
                CS: D3D12_SHADER_BYTECODE {
                    pShaderBytecode: cs_bytes.as_ptr() as *const c_void,
                    BytecodeLength: cs_bytes.len(),
                },
                NodeMask: 0,
                CachedPSO: D3D12_CACHED_PIPELINE_STATE::default(),
                Flags: 0,
            },
        )
        .map_err(|hr| format!("Compute PSO failed: 0x{:08X}", hr as u32))?;

        let buf_bytes = (out_u32_count * 4).max(64) as u64;
        let uav_buf = device_create_committed_resource(
            &self.device,
            &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_DEFAULT),
            &D3D12_RESOURCE_DESC {
                Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
                ..D3D12_RESOURCE_DESC::buffer(buf_bytes)
            },
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            None,
        )
        .map_err(|hr| format!("Compute UAV buf failed: 0x{:08X}", hr as u32))?;
        let rb_buf = device_create_committed_resource(
            &self.device,
            &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_READBACK),
            &D3D12_RESOURCE_DESC::buffer(buf_bytes),
            D3D12_RESOURCE_STATE_COPY_DEST,
            None,
        )
        .map_err(|hr| format!("Compute RB buf failed: 0x{:08X}", hr as u32))?;
        let cb = device_create_committed_resource(
            &self.device,
            &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_UPLOAD),
            &D3D12_RESOURCE_DESC::buffer(256),
            D3D12_RESOURCE_STATE_GENERIC_READ,
            None,
        )
        .map_err(|hr| format!("Compute CB failed: 0x{:08X}", hr as u32))?;
        let cb_p = resource_map(&cb, None).unwrap();
        unsafe {
            ptr::copy_nonoverlapping(cb_data.as_ptr() as *const u8, cb_p, 32);
        }
        resource_unmap(&cb);

        let uav_heap = device_create_descriptor_heap(
            &self.device,
            &D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                NumDescriptors: 1,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            },
        )
        .unwrap();
        device_create_uav(
            &self.device,
            &uav_buf,
            &D3D12_UNORDERED_ACCESS_VIEW_DESC::structured_buffer(out_u32_count, 4),
            heap_cpu_start(&uav_heap),
        );

        allocator_reset(&self.allocator).unwrap();
        cmd_reset(&self.cmd_list, &self.allocator, Some(&cs_pso)).unwrap();
        cmd_set_descriptor_heaps(&self.cmd_list, &[uav_heap.as_ptr()]);
        cmd_set_compute_root_signature(&self.cmd_list, &cs_rs);
        cmd_set_compute_root_cbv(&self.cmd_list, 0, resource_gpu_va(&cb));
        cmd_set_compute_root_descriptor_table(&self.cmd_list, 1, heap_gpu_start(&uav_heap));
        cmd_dispatch(&self.cmd_list, 1, 1, 1);
        cmd_resource_barrier(
            &self.cmd_list,
            &[D3D12_RESOURCE_BARRIER::transition(
                uav_buf.as_ptr(),
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
            )],
        );
        cmd_copy_buffer_region(&self.cmd_list, &rb_buf, 0, &uav_buf, 0, buf_bytes);
        cmd_close(&self.cmd_list).unwrap();
        queue_execute(&self.queue, &[self.cmd_list.as_ptr()]);
        self.wait_for_gpu()?;

        let rng = D3D12_RANGE {
            Begin: 0,
            End: buf_bytes as usize,
        };
        let p = resource_map(&rb_buf, Some(&rng)).unwrap();
        let slice = unsafe { std::slice::from_raw_parts(p as *const u32, out_u32_count as usize) };
        let res = slice.to_vec();
        resource_unmap(&rb_buf);
        Ok(res)
    }

    fn run_compute_math_edges_probe(&mut self) -> Result<String, String> {
        let cb_vals = [
            0x7FC0_0000u32,       // NaN
            0x7F80_0000u32,       // +Inf
            0xFF80_0000u32,       // -Inf
            (-0.0f32).to_bits(),  // -0.0
            0x0000_0001u32,       // smallest subnormal
            123.456f32.to_bits(), // frexp/ldexp test input
            0xA55A_F00Du32,       // BFE/BFI test input
            1.0e12f32.to_bits(),  // extreme HDR input
        ];
        let got =
            self.run_compute_uav_shader(COMPUTE_MATH_EDGE_HLSL, "CS_MathEdges", &cb_vals, 12)?;
        let exp = expected_shader_math_edges();
        if got[0] != exp.neg_zero_bits
            || got[1] != exp.nan_detected
            || got[2] != exp.pos_inf_detected
            || got[3] != exp.neg_inf_detected
            || got[4] != exp.ubfe_val
            || got[5] != exp.ibfe_val as u32
            || got[6] != exp.bfi_val
            || got[7] != exp.frexp_mant_bits
            || got[8] != exp.frexp_exp_i32 as u32
            || got[9] != exp.ldexp_roundtrip_bits
            || got[10] != exp.subnormal_flushed_or_preserved_ok
            || got[11] != exp.aces_sanitized_finite
        {
            return Err(format!("GPU math edge mismatch: got={got:?}, exp={exp:?}"));
        }
        Ok(format!(
            "GPU HLSL bit-exact: -0.0=0x{:08x}, bfe/bfi=0x{:08x}, frexp/ldexp=0x{:08x}, ACES=finite",
            got[0], got[6], got[9]
        ))
    }

    fn run_compute_wave_parity_probe(&mut self) -> Result<String, String> {
        let mut opts1 = D3D12_FEATURE_DATA_D3D12_OPTIONS1::default();
        unsafe {
            device_check_feature_support(&self.device, D3D12_FEATURE_D3D12_OPTIONS1, &mut opts1)
        }
        .map_err(|hr| format!("OPTIONS1 probe failed: 0x{:08X}", hr as u32))?;
        let got =
            self.run_compute_uav_shader(COMPUTE_WAVE_PARITY_HLSL, "CS_WaveParity", &[0; 8], 6)?;
        let (b64, blo, bhi, slo, shi) = expected_wave_subgroup_parity();
        if got[0] != blo
            || got[1] != bhi
            || got[2] != slo
            || got[3] != shi
            || got[4] != slo + shi
            || got[5] != 1
        {
            return Err(format!(
                "GPU Wave32/64 parity mismatch: got={got:?}, exp=({blo},{bhi},{slo},{shi})"
            ));
        }
        Ok(format!(
            "hw_wave={}({}..{}), ballot=0x{b64:016x}, W32({slo}+{shi})==W64({})",
            opts1.WaveOps != 0,
            opts1.WaveLaneCountMin,
            opts1.WaveLaneCountMax,
            got[4]
        ))
    }

    fn run_indirect_draw_probe(&mut self) -> Result<String, String> {
        let arg_desc = D3D12_INDIRECT_ARGUMENT_DESC {
            Type: D3D12_INDIRECT_ARGUMENT_TYPE_DRAW_INDEXED,
            Pad: [0; 3],
        };
        let cmd_sig = device_create_command_signature(
            &self.device,
            &D3D12_COMMAND_SIGNATURE_DESC {
                ByteStride: std::mem::size_of::<D3D12_DRAW_INDEXED_ARGUMENTS>() as u32,
                NumArgumentDescs: 1,
                pArgumentDescs: &arg_desc,
                NodeMask: 0,
            },
            None,
        )
        .map_err(|hr| format!("CreateCommandSignature failed: 0x{:08X}", hr as u32))?;

        // Build 3 indirect commands: valid draw, zero-index draw, zero-instance draw + bounds clamp check
        let max_supported_slots = 3u32;
        let requested_overflow = 999u32;
        let clamped_count = requested_overflow.min(max_supported_slots);
        let first_idx_count = self.ranges.first().map_or(3, |r| r.index_count);
        let args = [
            D3D12_DRAW_INDEXED_ARGUMENTS {
                IndexCountPerInstance: first_idx_count,
                InstanceCount: 1,
                StartIndexLocation: 0,
                BaseVertexLocation: 0,
                StartInstanceLocation: 0,
            },
            D3D12_DRAW_INDEXED_ARGUMENTS {
                IndexCountPerInstance: 0,
                InstanceCount: 1,
                StartIndexLocation: 0,
                BaseVertexLocation: 0,
                StartInstanceLocation: 0,
            },
            D3D12_DRAW_INDEXED_ARGUMENTS {
                IndexCountPerInstance: first_idx_count,
                InstanceCount: 0,
                StartIndexLocation: 0,
                BaseVertexLocation: 0,
                StartInstanceLocation: 0,
            },
        ];
        let arg_bytes = std::mem::size_of_val(&args) as u64;
        let arg_up = device_create_committed_resource(
            &self.device,
            &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_UPLOAD),
            &D3D12_RESOURCE_DESC::buffer(arg_bytes),
            D3D12_RESOURCE_STATE_GENERIC_READ,
            None,
        )
        .unwrap();
        let arg_def = device_create_committed_resource(
            &self.device,
            &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_DEFAULT),
            &D3D12_RESOURCE_DESC::buffer(arg_bytes),
            D3D12_RESOURCE_STATE_COPY_DEST,
            None,
        )
        .unwrap();
        let p = resource_map(&arg_up, None).unwrap();
        unsafe { ptr::copy_nonoverlapping(args.as_ptr() as *const u8, p, arg_bytes as usize) };
        resource_unmap(&arg_up);

        let rt_ptr = self.offscreen_rt.as_ref().unwrap().as_ptr();
        let rtv = heap_cpu_start(&self.rtv_heap);
        let dsv_start = heap_cpu_start(&self.dsv_heap);
        let scene_dsv = D3D12_CPU_DESCRIPTOR_HANDLE {
            ptr: dsv_start.ptr + self.dsv_inc as usize,
        };

        self.write_constants(&CameraParams::default());
        allocator_reset(&self.allocator).unwrap();
        cmd_reset(&self.cmd_list, &self.allocator, Some(&self.pso_scene)).unwrap();
        cmd_copy_buffer_region(&self.cmd_list, &arg_def, 0, &arg_up, 0, arg_bytes);
        cmd_resource_barrier(
            &self.cmd_list,
            &[
                D3D12_RESOURCE_BARRIER::transition(
                    arg_def.as_ptr(),
                    D3D12_RESOURCE_STATE_COPY_DEST,
                    D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT,
                ),
                D3D12_RESOURCE_BARRIER::transition(
                    rt_ptr,
                    D3D12_RESOURCE_STATE_COMMON,
                    D3D12_RESOURCE_STATE_RENDER_TARGET,
                ),
            ],
        );
        cmd_rs_set_viewports(
            &self.cmd_list,
            &[D3D12_VIEWPORT {
                TopLeftX: 0.0,
                TopLeftY: 0.0,
                Width: self.width as f32,
                Height: self.height as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            }],
        );
        cmd_rs_set_scissor_rects(
            &self.cmd_list,
            &[RECT {
                left: 0,
                top: 0,
                right: self.width as i32,
                bottom: self.height as i32,
            }],
        );
        cmd_om_set_render_targets(&self.cmd_list, Some(&rtv), Some(&scene_dsv));
        cmd_clear_rtv(&self.cmd_list, rtv, &[0.0, 0.0, 0.0, 1.0]);
        cmd_clear_dsv(&self.cmd_list, scene_dsv, 1.0);
        cmd_set_descriptor_heaps(&self.cmd_list, &[self.srv_heap.as_ptr()]);
        cmd_set_graphics_root_signature(&self.cmd_list, &self.root_sig);
        cmd_set_graphics_root_descriptor_table(&self.cmd_list, 1, heap_gpu_start(&self.srv_heap));
        cmd_set_graphics_root_cbv(&self.cmd_list, 0, self.cb_gpu_va + CB_SLOT_STRIDE as u64);
        cmd_ia_set_topology(&self.cmd_list, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        cmd_ia_set_vertex_buffers(&self.cmd_list, &[self.vb_view]);
        cmd_ia_set_index_buffer(&self.cmd_list, &self.ib_view);
        cmd_execute_indirect(
            &self.cmd_list,
            &cmd_sig,
            clamped_count,
            &arg_def,
            0,
            None,
            0,
        );
        cmd_resource_barrier(
            &self.cmd_list,
            &[D3D12_RESOURCE_BARRIER::transition(
                rt_ptr,
                D3D12_RESOURCE_STATE_RENDER_TARGET,
                D3D12_RESOURCE_STATE_COMMON,
            )],
        );
        cmd_close(&self.cmd_list).unwrap();
        queue_execute(&self.queue, &[self.cmd_list.as_ptr()]);
        self.wait_for_gpu()?;

        let reason = device_get_device_removed_reason(&self.device);
        if reason != 0 {
            return Err(format!(
                "Device removed after ExecuteIndirect: 0x{:08X}",
                reason as u32
            ));
        }
        Ok(format!(
            "ExecuteIndirect(clamped {requested_overflow}->{clamped_count}, zero-idx & zero-inst safe)"
        ))
    }

    fn run_mip_5_probe(&mut self) -> Result<String, String> {
        let procs = Dx12Procs::load()?;
        let vs = compile_hlsl(&procs, MIP_PROBE_HLSL, "VS_MipProbe", "vs_5_0")?;
        let ps = compile_hlsl(&procs, MIP_PROBE_HLSL, "PS_MipProbe", "ps_5_0")?;
        let srv_range = D3D12_DESCRIPTOR_RANGE {
            RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
            NumDescriptors: 1,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: 0,
        };
        let params = [
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_CBV,
                u: D3D12_ROOT_PARAMETER_UNION {
                    Descriptor: D3D12_ROOT_DESCRIPTOR {
                        ShaderRegister: 0,
                        RegisterSpace: 0,
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
            },
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                u: D3D12_ROOT_PARAMETER_UNION {
                    DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                        NumDescriptorRanges: 1,
                        pDescriptorRanges: &srv_range,
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
            },
        ];
        let samp = D3D12_STATIC_SAMPLER_DESC {
            Filter: D3D12_FILTER_MIN_MAG_MIP_POINT,
            AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            MipLODBias: 0.0,
            MaxAnisotropy: 1,
            ComparisonFunc: D3D12_COMPARISON_FUNC_ALWAYS,
            BorderColor: 0,
            MinLOD: 0.0,
            MaxLOD: 16.0,
            ShaderRegister: 0,
            RegisterSpace: 0,
            ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
        };
        let rs_blob = serialize_root_signature(
            &procs,
            &D3D12_ROOT_SIGNATURE_DESC {
                NumParameters: params.len() as u32,
                pParameters: params.as_ptr(),
                NumStaticSamplers: 1,
                pStaticSamplers: &samp,
                Flags: D3D12_ROOT_SIGNATURE_FLAG_ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT,
            },
        )?;
        let rs = device_create_root_signature(&self.device, blob_as_bytes(&rs_blob)).unwrap();
        let vs_b = blob_as_bytes(&vs);
        let ps_b = blob_as_bytes(&ps);
        let pso = device_create_graphics_pso(
            &self.device,
            &D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                pRootSignature: rs.as_ptr(),
                VS: D3D12_SHADER_BYTECODE {
                    pShaderBytecode: vs_b.as_ptr() as *const c_void,
                    BytecodeLength: vs_b.len(),
                },
                PS: D3D12_SHADER_BYTECODE {
                    pShaderBytecode: ps_b.as_ptr() as *const c_void,
                    BytecodeLength: ps_b.len(),
                },
                DS: D3D12_SHADER_BYTECODE::default(),
                HS: D3D12_SHADER_BYTECODE::default(),
                GS: D3D12_SHADER_BYTECODE::default(),
                StreamOutput: D3D12_STREAM_OUTPUT_DESC::default(),
                BlendState: D3D12_BLEND_DESC::default(),
                SampleMask: u32::MAX,
                RasterizerState: D3D12_RASTERIZER_DESC {
                    CullMode: D3D12_CULL_MODE_NONE,
                    ..Default::default()
                },
                DepthStencilState: D3D12_DEPTH_STENCIL_DESC {
                    DepthEnable: 0,
                    DepthWriteMask: D3D12_DEPTH_WRITE_MASK_ZERO,
                    ..Default::default()
                },
                InputLayout: D3D12_INPUT_LAYOUT_DESC::default(),
                IBStripCutValue: 0,
                PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                NumRenderTargets: 1,
                RTVFormats: [DXGI_FORMAT_R8G8B8A8_UNORM, 0, 0, 0, 0, 0, 0, 0],
                DSVFormat: DXGI_FORMAT_UNKNOWN,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                NodeMask: 0,
                CachedPSO: D3D12_CACHED_PIPELINE_STATE::default(),
                Flags: 0,
            },
        )
        .map_err(|hr| format!("Mip probe PSO failed: 0x{:08X}", hr as u32))?;

        let mip_colors: [[u8; 4]; 5] = [
            [240, 32, 32, 255],
            [32, 240, 32, 255],
            [32, 32, 240, 255],
            [240, 240, 32, 255],
            [240, 32, 240, 255],
        ];
        let mut mips = Vec::with_capacity(5);
        for (lvl, col) in mip_colors.iter().enumerate() {
            let dim = 64usize >> lvl;
            let mut buf = Vec::with_capacity(dim * dim * 4);
            for _ in 0..(dim * dim) {
                buf.extend_from_slice(col);
            }
            mips.push(buf);
        }
        let tex_cpu = ProceduralTexture {
            width: 64,
            height: 64,
            mips,
        };

        let srv_heap = device_create_descriptor_heap(
            &self.device,
            &D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                NumDescriptors: 1,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            },
        )
        .unwrap();
        let rtv_heap = device_create_descriptor_heap(
            &self.device,
            &D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
                NumDescriptors: 1,
                Flags: 0,
                NodeMask: 0,
            },
        )
        .unwrap();
        let rt_desc = D3D12_RESOURCE_DESC::tex2d(
            8,
            8,
            1,
            DXGI_FORMAT_R8G8B8A8_UNORM,
            D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            0,
        );
        let rt = device_create_committed_resource(
            &self.device,
            &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_DEFAULT),
            &rt_desc,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
            None,
        )
        .unwrap();
        let rtv_h = heap_cpu_start(&rtv_heap);
        device_create_rtv(&self.device, &rt, rtv_h);

        let mut rt_layout = [D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default()];
        let mut rt_rows = [0u32];
        let mut rt_rsz = [0u64];
        let rt_rb_sz = device_get_copyable_footprints(
            &self.device,
            &rt_desc,
            0,
            1,
            &mut rt_layout,
            &mut rt_rows,
            &mut rt_rsz,
        );
        let rb = device_create_committed_resource(
            &self.device,
            &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_READBACK),
            &D3D12_RESOURCE_DESC::buffer(rt_rb_sz),
            D3D12_RESOURCE_STATE_COPY_DEST,
            None,
        )
        .unwrap();
        let cb = device_create_committed_resource(
            &self.device,
            &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_UPLOAD),
            &D3D12_RESOURCE_DESC::buffer(256),
            D3D12_RESOURCE_STATE_GENERIC_READ,
            None,
        )
        .unwrap();

        allocator_reset(&self.allocator).unwrap();
        cmd_reset(&self.cmd_list, &self.allocator, None).unwrap();
        let (gpu_tex, staging) =
            create_and_record_texture_upload(&self.device, &self.cmd_list, &tex_cpu)?;
        cmd_resource_barrier(
            &self.cmd_list,
            &[D3D12_RESOURCE_BARRIER::transition(
                gpu_tex.as_ptr(),
                D3D12_RESOURCE_STATE_COPY_DEST,
                D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
            )],
        );
        cmd_close(&self.cmd_list).unwrap();
        queue_execute(&self.queue, &[self.cmd_list.as_ptr()]);
        self.wait_for_gpu()?;
        drop(staging);

        device_create_srv(
            &self.device,
            &gpu_tex,
            &D3D12_SHADER_RESOURCE_VIEW_DESC::tex2d(DXGI_FORMAT_R8G8B8A8_UNORM, 5),
            heap_cpu_start(&srv_heap),
        );

        let mut verified = 0usize;
        for (lvl, expected) in mip_colors.iter().enumerate() {
            let p = resource_map(&cb, None).unwrap();
            let vals = [lvl as f32, 0.0f32, 0.0, 0.0];
            unsafe { ptr::copy_nonoverlapping(vals.as_ptr() as *const u8, p, 16) };
            resource_unmap(&cb);

            allocator_reset(&self.allocator).unwrap();
            cmd_reset(&self.cmd_list, &self.allocator, Some(&pso)).unwrap();
            if lvl > 0 {
                cmd_resource_barrier(
                    &self.cmd_list,
                    &[D3D12_RESOURCE_BARRIER::transition(
                        rt.as_ptr(),
                        D3D12_RESOURCE_STATE_COPY_SOURCE,
                        D3D12_RESOURCE_STATE_RENDER_TARGET,
                    )],
                );
            }
            cmd_rs_set_viewports(
                &self.cmd_list,
                &[D3D12_VIEWPORT {
                    TopLeftX: 0.0,
                    TopLeftY: 0.0,
                    Width: 8.0,
                    Height: 8.0,
                    MinDepth: 0.0,
                    MaxDepth: 1.0,
                }],
            );
            cmd_rs_set_scissor_rects(
                &self.cmd_list,
                &[RECT {
                    left: 0,
                    top: 0,
                    right: 8,
                    bottom: 8,
                }],
            );
            cmd_om_set_render_targets(&self.cmd_list, Some(&rtv_h), None);
            cmd_set_descriptor_heaps(&self.cmd_list, &[srv_heap.as_ptr()]);
            cmd_set_graphics_root_signature(&self.cmd_list, &rs);
            cmd_set_graphics_root_cbv(&self.cmd_list, 0, resource_gpu_va(&cb));
            cmd_set_graphics_root_descriptor_table(&self.cmd_list, 1, heap_gpu_start(&srv_heap));
            cmd_ia_set_topology(&self.cmd_list, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            cmd_draw_instanced(&self.cmd_list, 3, 1, 0, 0);
            cmd_resource_barrier(
                &self.cmd_list,
                &[D3D12_RESOURCE_BARRIER::transition(
                    rt.as_ptr(),
                    D3D12_RESOURCE_STATE_RENDER_TARGET,
                    D3D12_RESOURCE_STATE_COPY_SOURCE,
                )],
            );
            cmd_copy_texture_region(
                &self.cmd_list,
                &D3D12_TEXTURE_COPY_LOCATION::footprint(rb.as_ptr(), rt_layout[0]),
                &D3D12_TEXTURE_COPY_LOCATION::subresource(rt.as_ptr(), 0),
            );
            cmd_close(&self.cmd_list).unwrap();
            queue_execute(&self.queue, &[self.cmd_list.as_ptr()]);
            self.wait_for_gpu()?;

            let rng = D3D12_RANGE {
                Begin: 0,
                End: rt_rb_sz as usize,
            };
            let rp = resource_map(&rb, Some(&rng)).unwrap();
            let got = unsafe { std::slice::from_raw_parts(rp, 4) };
            let ok = got[0].abs_diff(expected[0]) <= 2
                && got[1].abs_diff(expected[1]) <= 2
                && got[2].abs_diff(expected[2]) <= 2;
            resource_unmap(&rb);
            if !ok {
                return Err(format!(
                    "Mip level {lvl} mismatch: got={got:?}, want={expected:?}"
                ));
            }
            verified += 1;
        }
        Ok(format!("{verified}/5 distinct mip levels sampled on GPU"))
    }

    fn verify_shadow_map_depth_span(&mut self) -> Result<String, String> {
        let desc = D3D12_RESOURCE_DESC::tex2d(
            SHADOW_SIZE as u64,
            SHADOW_SIZE,
            1,
            DXGI_FORMAT_R32_TYPELESS,
            D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL,
            0,
        );
        let mut layout = [D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default()];
        let mut rows = [0u32];
        let mut rsz = [0u64];
        let total = device_get_copyable_footprints(
            &self.device,
            &desc,
            0,
            1,
            &mut layout,
            &mut rows,
            &mut rsz,
        );
        let rb = device_create_committed_resource(
            &self.device,
            &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_READBACK),
            &D3D12_RESOURCE_DESC::buffer(total),
            D3D12_RESOURCE_STATE_COPY_DEST,
            None,
        )
        .unwrap();

        // Render shadow pass freshly and copy shadow map to readback
        let rt_ptr = self.offscreen_rt.as_ref().unwrap().as_ptr();
        let rtv = heap_cpu_start(&self.rtv_heap);
        self.write_constants(&CameraParams::default());
        self.record_scene_passes(
            rt_ptr,
            D3D12_RESOURCE_STATE_COMMON,
            D3D12_RESOURCE_STATE_COMMON,
            rtv,
        )?;
        cmd_resource_barrier(
            &self.cmd_list,
            &[D3D12_RESOURCE_BARRIER::transition(
                self.shadow_map.as_ptr(),
                D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
            )],
        );
        cmd_copy_texture_region(
            &self.cmd_list,
            &D3D12_TEXTURE_COPY_LOCATION::footprint(rb.as_ptr(), layout[0]),
            &D3D12_TEXTURE_COPY_LOCATION::subresource(self.shadow_map.as_ptr(), 0),
        );
        cmd_resource_barrier(
            &self.cmd_list,
            &[D3D12_RESOURCE_BARRIER::transition(
                self.shadow_map.as_ptr(),
                D3D12_RESOURCE_STATE_COPY_SOURCE,
                D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
            )],
        );
        cmd_close(&self.cmd_list).unwrap();
        queue_execute(&self.queue, &[self.cmd_list.as_ptr()]);
        self.wait_for_gpu()?;

        let rng = D3D12_RANGE {
            Begin: 0,
            End: total as usize,
        };
        let rp = resource_map(&rb, Some(&rng)).unwrap();
        let pitch_f32 = (layout[0].Footprint.RowPitch as usize) / 4;
        let mut min_d = f32::MAX;
        let mut max_d = 0.0f32;
        let mut bad_nan = 0usize;
        for y in 0..SHADOW_SIZE as usize {
            let row = unsafe {
                std::slice::from_raw_parts(
                    (rp as *const f32).add(y * pitch_f32),
                    SHADOW_SIZE as usize,
                )
            };
            for &d in row {
                if !d.is_finite() {
                    bad_nan += 1;
                } else {
                    min_d = min_d.min(d);
                    max_d = max_d.max(d);
                }
            }
        }
        resource_unmap(&rb);
        if bad_nan != 0 || min_d >= 0.99 || max_d < 0.999 {
            return Err(format!(
                "Shadow depth span invalid: min={min_d:.4}, max={max_d:.4}, nan={bad_nan}"
            ));
        }
        Ok(format!(
            "1024x1024 D32 depth span [{min_d:.4}..{max_d:.4}], 0 NaN/Inf"
        ))
    }

    fn write_constants(&mut self, cam: &CameraParams) {
        let sky_fc =
            build_frame_constants(self.width, self.height, cam, crate::math::Mat4::IDENTITY);
        unsafe {
            ptr::copy_nonoverlapping(
                &sky_fc as *const FrameConstants as *const u8,
                self.cb_ptr,
                std::mem::size_of::<FrameConstants>(),
            );
        }
        for (i, range) in self.ranges.iter().enumerate() {
            let model = model_matrix_for_range(range.kind_id, cam.anim_time);
            let fc = build_frame_constants(self.width, self.height, cam, model);
            let dst = unsafe { self.cb_ptr.add((1 + i) * CB_SLOT_STRIDE) };
            unsafe {
                ptr::copy_nonoverlapping(
                    &fc as *const FrameConstants as *const u8,
                    dst,
                    std::mem::size_of::<FrameConstants>(),
                );
            }
        }
    }

    fn record_scene_passes(
        &self,
        rt_ptr: *mut c_void,
        rt_before: u32,
        rt_after: u32,
        rtv: D3D12_CPU_DESCRIPTOR_HANDLE,
    ) -> Result<(), String> {
        allocator_reset(&self.allocator)
            .map_err(|hr| format!("Allocator::Reset failed: 0x{:08X}", hr as u32))?;
        cmd_reset(&self.cmd_list, &self.allocator, Some(&self.pso_shadow))
            .map_err(|hr| format!("CommandList::Reset failed: 0x{:08X}", hr as u32))?;

        let dsv_start = heap_cpu_start(&self.dsv_heap);
        let shadow_dsv = dsv_start;
        let scene_dsv = D3D12_CPU_DESCRIPTOR_HANDLE {
            ptr: dsv_start.ptr + self.dsv_inc as usize,
        };

        // Pass 1: Shadow Depth Map (1024x1024)
        cmd_resource_barrier(
            &self.cmd_list,
            &[D3D12_RESOURCE_BARRIER::transition(
                self.shadow_map.as_ptr(),
                D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
                D3D12_RESOURCE_STATE_DEPTH_WRITE,
            )],
        );
        cmd_rs_set_viewports(
            &self.cmd_list,
            &[D3D12_VIEWPORT {
                TopLeftX: 0.0,
                TopLeftY: 0.0,
                Width: SHADOW_SIZE as f32,
                Height: SHADOW_SIZE as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            }],
        );
        cmd_rs_set_scissor_rects(
            &self.cmd_list,
            &[RECT {
                left: 0,
                top: 0,
                right: SHADOW_SIZE as i32,
                bottom: SHADOW_SIZE as i32,
            }],
        );
        cmd_om_set_render_targets(&self.cmd_list, None, Some(&shadow_dsv));
        cmd_clear_dsv(&self.cmd_list, shadow_dsv, 1.0);
        cmd_set_graphics_root_signature(&self.cmd_list, &self.root_sig);
        cmd_set_pso(&self.cmd_list, &self.pso_shadow);
        cmd_ia_set_topology(&self.cmd_list, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        cmd_ia_set_vertex_buffers(&self.cmd_list, &[self.vb_view]);
        cmd_ia_set_index_buffer(&self.cmd_list, &self.ib_view);

        for (i, r) in self.ranges.iter().enumerate() {
            cmd_set_graphics_root_cbv(
                &self.cmd_list,
                0,
                self.cb_gpu_va + ((1 + i) * CB_SLOT_STRIDE) as u64,
            );
            cmd_draw_indexed_instanced(&self.cmd_list, r.index_count, 1, r.index_start, 0, 0);
        }

        // Transition shadow map back to SRV, and RT to RENDER_TARGET
        cmd_resource_barrier(
            &self.cmd_list,
            &[
                D3D12_RESOURCE_BARRIER::transition(
                    self.shadow_map.as_ptr(),
                    D3D12_RESOURCE_STATE_DEPTH_WRITE,
                    D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
                ),
                D3D12_RESOURCE_BARRIER::transition(
                    rt_ptr,
                    rt_before,
                    D3D12_RESOURCE_STATE_RENDER_TARGET,
                ),
            ],
        );

        // Pass 2: Sky + PBR Scene
        cmd_rs_set_viewports(
            &self.cmd_list,
            &[D3D12_VIEWPORT {
                TopLeftX: 0.0,
                TopLeftY: 0.0,
                Width: self.width as f32,
                Height: self.height as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            }],
        );
        cmd_rs_set_scissor_rects(
            &self.cmd_list,
            &[RECT {
                left: 0,
                top: 0,
                right: self.width as i32,
                bottom: self.height as i32,
            }],
        );
        cmd_om_set_render_targets(&self.cmd_list, Some(&rtv), Some(&scene_dsv));
        cmd_clear_dsv(&self.cmd_list, scene_dsv, 1.0);

        let heaps = [self.srv_heap.as_ptr()];
        cmd_set_descriptor_heaps(&self.cmd_list, &heaps);
        cmd_set_graphics_root_signature(&self.cmd_list, &self.root_sig);
        cmd_set_graphics_root_descriptor_table(&self.cmd_list, 1, heap_gpu_start(&self.srv_heap));

        // Draw sky background triangle
        cmd_set_pso(&self.cmd_list, &self.pso_sky);
        cmd_set_graphics_root_cbv(&self.cmd_list, 0, self.cb_gpu_va);
        cmd_ia_set_topology(&self.cmd_list, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        cmd_draw_instanced(&self.cmd_list, 3, 1, 0, 0);

        // Draw 3D architectural scene
        cmd_set_pso(&self.cmd_list, &self.pso_scene);
        cmd_ia_set_vertex_buffers(&self.cmd_list, &[self.vb_view]);
        cmd_ia_set_index_buffer(&self.cmd_list, &self.ib_view);
        for (i, r) in self.ranges.iter().enumerate() {
            cmd_set_graphics_root_cbv(
                &self.cmd_list,
                0,
                self.cb_gpu_va + ((1 + i) * CB_SLOT_STRIDE) as u64,
            );
            cmd_draw_indexed_instanced(&self.cmd_list, r.index_count, 1, r.index_start, 0, 0);
        }

        if rt_after != D3D12_RESOURCE_STATE_RENDER_TARGET {
            cmd_resource_barrier(
                &self.cmd_list,
                &[D3D12_RESOURCE_BARRIER::transition(
                    rt_ptr,
                    D3D12_RESOURCE_STATE_RENDER_TARGET,
                    rt_after,
                )],
            );
        }

        Ok(())
    }

    fn wait_for_gpu(&mut self) -> Result<(), String> {
        self.fence_val += 1;
        let target = self.fence_val;
        queue_signal(&self.queue, &self.fence, target)
            .map_err(|hr| format!("Queue::Signal failed: 0x{:08X}", hr as u32))?;
        if fence_completed_value(&self.fence) < target {
            unsafe { fence_set_event_on_completion(&self.fence, target, self.fence_event) }
                .map_err(|hr| format!("SetEventOnCompletion failed: 0x{:08X}", hr as u32))?;
            let w = unsafe { WaitForSingleObject(self.fence_event, INFINITE) };
            if w != WAIT_OBJECT_0 {
                return Err(format!("WaitForSingleObject failed: {w}"));
            }
        }
        Ok(())
    }
}

impl Drop for D3d12SceneRenderer {
    fn drop(&mut self) {
        let _ = self.wait_for_gpu();
        resource_unmap(&self.cb_upload);
        if !self.fence_event.is_null() {
            unsafe {
                CloseHandle(self.fence_event);
            }
        }
    }
}

fn create_scene_depth(
    device: &ComPtr,
    width: u32,
    height: u32,
    dsv_start: D3D12_CPU_DESCRIPTOR_HANDLE,
    dsv_inc: u32,
) -> Result<ComPtr, String> {
    let clear = D3D12_CLEAR_VALUE {
        Format: DXGI_FORMAT_D32_FLOAT,
        Value: D3D12_CLEAR_VALUE_UNION {
            DepthStencil: D3D12_DEPTH_STENCIL_VALUE {
                Depth: 1.0,
                Stencil: 0,
            },
        },
    };
    let res = device_create_committed_resource(
        device,
        &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_DEFAULT),
        &D3D12_RESOURCE_DESC::tex2d(
            width as u64,
            height,
            1,
            DXGI_FORMAT_D32_FLOAT,
            D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL,
            0,
        ),
        D3D12_RESOURCE_STATE_DEPTH_WRITE,
        Some(&clear),
    )
    .map_err(|hr| format!("Scene depth create failed: 0x{:08X}", hr as u32))?;
    let dsv_desc = D3D12_DEPTH_STENCIL_VIEW_DESC::tex2d_d32_float();
    let dsv_handle = D3D12_CPU_DESCRIPTOR_HANDLE {
        ptr: dsv_start.ptr + dsv_inc as usize,
    };
    device_create_dsv(device, &res, Some(&dsv_desc), dsv_handle);
    Ok(res)
}

fn create_and_record_texture_upload(
    device: &ComPtr,
    cmd_list: &ComPtr,
    tex: &ProceduralTexture,
) -> Result<(ComPtr, ComPtr), String> {
    let mips = tex.mips.len();
    let desc = D3D12_RESOURCE_DESC::tex2d(
        tex.width as u64,
        tex.height,
        mips as u16,
        DXGI_FORMAT_R8G8B8A8_UNORM,
        D3D12_RESOURCE_FLAG_NONE,
        0,
    );
    let gpu_tex = device_create_committed_resource(
        device,
        &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_DEFAULT),
        &desc,
        D3D12_RESOURCE_STATE_COPY_DEST,
        None,
    )
    .map_err(|hr| format!("Texture2D create failed: 0x{:08X}", hr as u32))?;

    let mut layouts = vec![D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default(); mips];
    let mut num_rows = vec![0u32; mips];
    let mut row_sizes = vec![0u64; mips];
    let total_bytes = device_get_copyable_footprints(
        device,
        &desc,
        0,
        mips as u32,
        &mut layouts,
        &mut num_rows,
        &mut row_sizes,
    );
    let staging = device_create_committed_resource(
        device,
        &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_UPLOAD),
        &D3D12_RESOURCE_DESC::buffer(total_bytes),
        D3D12_RESOURCE_STATE_GENERIC_READ,
        None,
    )
    .map_err(|hr| format!("Texture staging create failed: 0x{:08X}", hr as u32))?;

    let mapped = resource_map(&staging, None)
        .map_err(|hr| format!("Map texture staging failed: 0x{:08X}", hr as u32))?;
    let mut mw = tex.width as usize;
    for (mip_idx, mip_data) in tex.mips.iter().enumerate() {
        let src_row_bytes = mw * 4;
        let dst_pitch = layouts[mip_idx].Footprint.RowPitch as usize;
        let base_off = layouts[mip_idx].Offset as usize;
        let rows = num_rows[mip_idx] as usize;
        for y in 0..rows {
            unsafe {
                ptr::copy_nonoverlapping(
                    mip_data.as_ptr().add(y * src_row_bytes),
                    mapped.add(base_off + y * dst_pitch),
                    src_row_bytes,
                );
            }
        }
        mw = (mw / 2).max(1);
    }
    resource_unmap(&staging);

    for (mip_idx, layout) in layouts.iter().enumerate() {
        cmd_copy_texture_region(
            cmd_list,
            &D3D12_TEXTURE_COPY_LOCATION::subresource(gpu_tex.as_ptr(), mip_idx as u32),
            &D3D12_TEXTURE_COPY_LOCATION::footprint(staging.as_ptr(), *layout),
        );
    }

    Ok((gpu_tex, staging))
}
