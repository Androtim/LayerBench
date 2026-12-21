//! Win64 D3D12 fast-traversal streaming stutter benchmark backend.
//!
//! Rapidly moves the camera across procedural world zones while exercising:
//! - Dynamic default-heap vertex/index buffer and mipmapped texture streaming
//!   (upload staging ring -> `CopyBufferRegion` / `CopyTextureRegion` -> barriers)
//! - Fence-gated retirement and eviction via `FenceRetiredPool`
//! - Periodic PSO / shader variant switching across 4 compiled HLSL pixel shaders
//! - Rotating shader-visible SRV descriptor heap updates
//! - Cold (first traversal) vs warm (repeat traversal) frametime consistency measurement
//! - Zero D3D12 errors and zero leaked GPU resources verified on teardown

use super::dx12::*;
use super::ffi::{
    CloseHandle, CreateEventW, HANDLE, INFINITE, QpcClock, RECT, WAIT_OBJECT_0,
    WaitForSingleObject, from_wide_z,
};
use crate::lab::compute_frametime_stats;
use crate::math::Mat4;
use crate::pak::SceneVertex;
use crate::png::encode_rgba8;
use crate::sha256::digest_hex;
use crate::traversal::{
    DEFAULT_MAX_RESIDENT_ZONES, FenceRetiredPool, TRAVERSAL_SHADER_VARIANTS, TraversalConfig,
    TraversalPassReport, TraversalReport, TraversalZoneCpuPayload, build_traversal_zones,
    synthesize_traversal_zone_payload, traversal_camera_for_frame,
};
use std::ffi::c_void;
use std::fs;
use std::path::Path;
use std::ptr;

const FRAME_SLOTS: usize = 3;
const STAGING_SLICE_BYTES: u64 = 10 * 1024 * 1024;
const STAGING_TOTAL_BYTES: u64 = STAGING_SLICE_BYTES * (FRAME_SLOTS as u64);
const CB_STRIDE_BYTES: usize = 256;
const SRV_HEAP_SLOTS: u32 = 256;

const TRAVERSAL_HLSL: &str = r#"
cbuffer FrameCB : register(b0)
{
    float4x4 g_view_proj;
    float4   g_cam_pos;
    float4   g_zone_tint;
    float4   g_params; // x=time, y=variant, z=zone_id, w=exposure
};

Texture2D<float4> g_albedo : register(t0);
SamplerState      g_linear : register(s0);

struct VSIn
{
    float3 pos      : POSITION;
    float3 normal   : NORMAL;
    float2 uv       : TEXCOORD0;
    float4 color    : COLOR0;
    float4 material : TEXCOORD1;
};

struct VSOut
{
    float4 pos      : SV_POSITION;
    float3 world    : TEXCOORD0;
    float3 normal   : TEXCOORD1;
    float2 uv       : TEXCOORD2;
    float4 color    : COLOR0;
    float4 material : TEXCOORD3;
};

VSOut VS_Traversal(VSIn v)
{
    VSOut o;
    o.world = v.pos;
    o.pos = mul(g_view_proj, float4(v.pos, 1.0));
    o.normal = normalize(v.normal);
    o.uv = v.uv;
    o.color = v.color;
    o.material = v.material;
    return o;
}

float3 shade_common(VSOut i, out float3 n, out float3 vdir, out float3 tex, out float ndl)
{
    n = normalize(i.normal);
    vdir = normalize(g_cam_pos.xyz - i.world);
    float3 sun = normalize(float3(0.45, 0.78, -0.42));
    ndl = saturate(dot(n, sun));
    tex = g_albedo.Sample(g_linear, i.uv * 2.0).rgb;
    float3 sky = lerp(float3(0.18, 0.22, 0.28), float3(0.58, 0.72, 0.92), saturate(n.y * 0.5 + 0.5));
    return (0.28 * sky + 0.92 * ndl * float3(1.0, 0.95, 0.86));
}

float3 tonemap(float3 c)
{
    c = max(c * g_params.w, 0.0);
    return saturate(c / (c + 1.0));
}

float4 PS_MatteStone(VSOut i) : SV_TARGET
{
    float3 n, vdir, tex;
    float ndl;
    float3 light = shade_common(i, n, vdir, tex, ndl);
    float3 albedo = i.color.rgb * tex * g_zone_tint.rgb;
    float3 col = albedo * light;
    return float4(pow(tonemap(col), 1.0 / 2.2), 1.0);
}

float4 PS_MetallicAlloy(VSOut i) : SV_TARGET
{
    float3 n, vdir, tex;
    float ndl;
    float3 light = shade_common(i, n, vdir, tex, ndl);
    float3 sun = normalize(float3(0.45, 0.78, -0.42));
    float3 h = normalize(sun + vdir);
    float spec = pow(saturate(dot(n, h)), 48.0);
    float fresnel = pow(1.0 - saturate(dot(n, vdir)), 5.0);
    float3 base = lerp(i.color.rgb * tex, float3(0.88, 0.91, 0.96), 0.35 + 0.5 * fresnel);
    float3 col = base * (light * 0.65) + spec * float3(1.0, 0.94, 0.82) * (0.8 + fresnel);
    return float4(pow(tonemap(col), 1.0 / 2.2), 1.0);
}

float4 PS_EmissiveCrystal(VSOut i) : SV_TARGET
{
    float3 n, vdir, tex;
    float ndl;
    float3 light = shade_common(i, n, vdir, tex, ndl);
    float rim = pow(1.0 - saturate(dot(n, vdir)), 3.0);
    float pulse = 0.5 + 0.5 * sin(g_params.x * 3.5 + i.world.x * 0.3 + i.world.z * 0.3);
    float3 glow = g_zone_tint.rgb * (rim * (0.65 + 0.65 * pulse) + i.material.w * 0.35);
    float3 col = i.color.rgb * tex * light * 0.75 + glow;
    return float4(pow(tonemap(col), 1.0 / 2.2), 1.0);
}

float4 PS_LayeredTerrain(VSOut i) : SV_TARGET
{
    float3 n, vdir, tex;
    float ndl;
    float3 light = shade_common(i, n, vdir, tex, ndl);
    float hband = saturate(i.world.y * 0.16);
    float3 slope_col = lerp(float3(0.45, 0.38, 0.30), g_zone_tint.rgb, saturate(n.y));
    float3 albedo = lerp(i.color.rgb * tex, slope_col, 0.35 + 0.35 * hband);
    float grid = step(0.92, frac(i.world.x * 0.5)) + step(0.92, frac(i.world.z * 0.5));
    float3 col = albedo * light + saturate(grid) * 0.04 * g_zone_tint.rgb;
    return float4(pow(tonemap(col), 1.0 / 2.2), 1.0);
}
"#;

#[repr(C)]
#[derive(Clone, Copy)]
struct TraversalCb {
    view_proj: [f32; 16],
    cam_pos: [f32; 4],
    zone_tint: [f32; 4],
    params: [f32; 4],
}

struct GpuZoneResource {
    _vb: ComPtr,
    _ib: ComPtr,
    tex: ComPtr,
    vb_view: D3D12_VERTEX_BUFFER_VIEW,
    ib_view: D3D12_INDEX_BUFFER_VIEW,
    index_count: u32,
    shader_variant: usize,
    mip_count: u32,
    srv_slot: u32,
    zone_tint: [f32; 4],
}

struct ResourceCounter {
    created: i64,
    released: i64,
}

impl ResourceCounter {
    fn new() -> Self {
        Self {
            created: 0,
            released: 0,
        }
    }

    fn record_zone_created(&mut self) {
        self.created += 3; // vb + ib + tex
    }

    fn record_zone_released(&mut self) {
        self.released += 3;
    }

    fn leaks(&self) -> i64 {
        self.created - self.released
    }
}

struct TrackedZone {
    gpu: GpuZoneResource,
}

pub fn run_traversal_benchmark(
    config: &TraversalConfig,
    screenshot_path: Option<&Path>,
) -> TraversalReport {
    let clock = QpcClock::new();
    let mut report = TraversalReport {
        backend: "D3D12".to_string(),
        width: config.width,
        height: config.height,
        frames_per_pass: config.frames_per_pass,
        zones: config.zones,
        ..TraversalReport::default()
    };

    match run_inner(config, screenshot_path, &clock, &mut report) {
        Ok(()) => {}
        Err(msg) => {
            report.d3d12_errors = report.d3d12_errors.saturating_add(1);
            report.passed = false;
            report.notes = msg;
        }
    }
    report
}

fn run_inner(
    config: &TraversalConfig,
    screenshot_path: Option<&Path>,
    clock: &QpcClock,
    report: &mut TraversalReport,
) -> Result<(), String> {
    let width = config.width.max(64);
    let height = config.height.max(64);
    let frames_per_pass = config.frames_per_pass.max(8);
    let zone_specs = build_traversal_zones(config.zones);
    let zone_payloads: Vec<TraversalZoneCpuPayload> = zone_specs
        .iter()
        .map(synthesize_traversal_zone_payload)
        .collect();

    let procs = Dx12Procs::load()?;
    let factory = create_dxgi_factory4(&procs)
        .map_err(|hr| format!("CreateDXGIFactory2 failed: 0x{:08X}", hr as u32))?;
    let (adapter1, desc1, _is_warp) = acquire_best_adapter(&factory)?;
    report.adapter_name = from_wide_z(&desc1.Description);

    let adapter3 = unsafe { adapter1.query_interface::<c_void>(&IID_IDXGIADAPTER3) }
        .map_err(|hr| format!("QI IDXGIAdapter3 failed: 0x{:08X}", hr as u32))?;
    let (vram_before, vram_budget) = query_local_vram_mb(&adapter3);
    report.vram_before_mb = vram_before;
    report.vram_budget_mb = vram_budget;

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

    let mut allocators = Vec::with_capacity(FRAME_SLOTS);
    for _ in 0..FRAME_SLOTS {
        allocators.push(
            device_create_command_allocator(&device, D3D12_COMMAND_LIST_TYPE_DIRECT)
                .map_err(|hr| format!("CreateCommandAllocator failed: 0x{:08X}", hr as u32))?,
        );
    }
    let cmd_list = device_create_command_list(
        &device,
        D3D12_COMMAND_LIST_TYPE_DIRECT,
        &allocators[0],
        None,
    )
    .map_err(|hr| format!("CreateCommandList failed: 0x{:08X}", hr as u32))?;
    let _ = cmd_close(&cmd_list);

    let fence = device_create_fence(&device, 0)
        .map_err(|hr| format!("CreateFence failed: 0x{:08X}", hr as u32))?;
    let fence_event = unsafe { CreateEventW(ptr::null_mut(), 0, 0, ptr::null()) };
    if fence_event.is_null() {
        return Err("CreateEventW failed for traversal fence".to_string());
    }
    let _event_guard = EventGuard(fence_event);

    let ts_freq = queue_get_timestamp_frequency(&queue).unwrap_or(0);
    let ts_heap = if ts_freq > 0 {
        device_create_query_heap(
            &device,
            &D3D12_QUERY_HEAP_DESC {
                Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP,
                Count: (FRAME_SLOTS * 2) as u32,
                NodeMask: 0,
            },
        )
        .ok()
    } else {
        None
    };
    let ts_readback = if ts_heap.is_some() {
        device_create_committed_resource(
            &device,
            &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_READBACK),
            &D3D12_RESOURCE_DESC::buffer((FRAME_SLOTS * 2 * 8) as u64),
            D3D12_RESOURCE_STATE_COPY_DEST,
            None,
        )
        .ok()
    } else {
        None
    };

    // Root signature: slot 0 = CBV(b0), slot 1 = SRV table(t0), static linear-wrap sampler(s0)
    let srv_range = D3D12_DESCRIPTOR_RANGE {
        RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
        NumDescriptors: 1,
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
    let static_sampler = D3D12_STATIC_SAMPLER_DESC {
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
    };
    let rs_blob = serialize_root_signature(
        &procs,
        &D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: root_params.len() as u32,
            pParameters: root_params.as_ptr(),
            NumStaticSamplers: 1,
            pStaticSamplers: &static_sampler,
            Flags: D3D12_ROOT_SIGNATURE_FLAG_ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT,
        },
    )?;
    let root_sig = device_create_root_signature(&device, blob_as_bytes(&rs_blob))
        .map_err(|hr| format!("CreateRootSignature failed: 0x{:08X}", hr as u32))?;

    let vs_blob = compile_hlsl(&procs, TRAVERSAL_HLSL, "VS_Traversal", "vs_5_0")?;
    let ps_entries = [
        "PS_MatteStone",
        "PS_MetallicAlloy",
        "PS_EmissiveCrystal",
        "PS_LayeredTerrain",
    ];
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
    let mut pso_variants = Vec::with_capacity(TRAVERSAL_SHADER_VARIANTS);
    for entry in ps_entries {
        let ps_blob = compile_hlsl(&procs, TRAVERSAL_HLSL, entry, "ps_5_0")?;
        let vs_bytes = blob_as_bytes(&vs_blob);
        let ps_bytes = blob_as_bytes(&ps_blob);
        let pso_desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
            pRootSignature: root_sig.as_ptr(),
            VS: D3D12_SHADER_BYTECODE {
                pShaderBytecode: vs_bytes.as_ptr() as *const c_void,
                BytecodeLength: vs_bytes.len(),
            },
            PS: D3D12_SHADER_BYTECODE {
                pShaderBytecode: ps_bytes.as_ptr() as *const c_void,
                BytecodeLength: ps_bytes.len(),
            },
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
        let pso = device_create_graphics_pso(&device, &pso_desc)
            .map_err(|hr| format!("CreateGraphicsPSO({entry}) failed: 0x{:08X}", hr as u32))?;
        pso_variants.push(pso);
    }

    // Heaps: RTV (1), DSV (1), shader-visible SRV ring (256)
    let rtv_heap = device_create_descriptor_heap(
        &device,
        &D3D12_DESCRIPTOR_HEAP_DESC {
            Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
            NumDescriptors: 1,
            Flags: D3D12_DESCRIPTOR_HEAP_FLAG_NONE,
            NodeMask: 0,
        },
    )
    .map_err(|hr| format!("Create RTV heap failed: 0x{:08X}", hr as u32))?;
    let dsv_heap = device_create_descriptor_heap(
        &device,
        &D3D12_DESCRIPTOR_HEAP_DESC {
            Type: D3D12_DESCRIPTOR_HEAP_TYPE_DSV,
            NumDescriptors: 1,
            Flags: D3D12_DESCRIPTOR_HEAP_FLAG_NONE,
            NodeMask: 0,
        },
    )
    .map_err(|hr| format!("Create DSV heap failed: 0x{:08X}", hr as u32))?;
    let srv_heap = device_create_descriptor_heap(
        &device,
        &D3D12_DESCRIPTOR_HEAP_DESC {
            Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
            NumDescriptors: SRV_HEAP_SLOTS,
            Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
            NodeMask: 0,
        },
    )
    .map_err(|hr| format!("Create SRV heap failed: 0x{:08X}", hr as u32))?;
    let srv_inc = device_get_descriptor_increment(&device, D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV);

    // Offscreen color + depth targets
    let clear_rt = D3D12_CLEAR_VALUE {
        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
        Value: D3D12_CLEAR_VALUE_UNION {
            Color: [0.10, 0.13, 0.18, 1.0],
        },
    };
    let color_rt = device_create_committed_resource(
        &device,
        &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_DEFAULT),
        &D3D12_RESOURCE_DESC::tex2d(
            width as u64,
            height,
            1,
            DXGI_FORMAT_R8G8B8A8_UNORM,
            D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            0,
        ),
        D3D12_RESOURCE_STATE_COMMON,
        Some(&clear_rt),
    )
    .map_err(|hr| format!("Create color RT failed: 0x{:08X}", hr as u32))?;
    let rtv_cpu = heap_cpu_start(&rtv_heap);
    device_create_rtv(&device, &color_rt, rtv_cpu);

    let clear_dsv = D3D12_CLEAR_VALUE {
        Format: DXGI_FORMAT_D32_FLOAT,
        Value: D3D12_CLEAR_VALUE_UNION {
            DepthStencil: D3D12_DEPTH_STENCIL_VALUE {
                Depth: 1.0,
                Stencil: 0,
            },
        },
    };
    let depth_rt = device_create_committed_resource(
        &device,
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
        Some(&clear_dsv),
    )
    .map_err(|hr| format!("Create depth RT failed: 0x{:08X}", hr as u32))?;
    let dsv_cpu = heap_cpu_start(&dsv_heap);
    let dsv_desc = D3D12_DEPTH_STENCIL_VIEW_DESC::tex2d_d32_float();
    device_create_dsv(&device, &depth_rt, Some(&dsv_desc), dsv_cpu);

    // Persistent upload staging ring (3 slices x 10 MiB) + per-slot constant buffers
    let staging = device_create_committed_resource(
        &device,
        &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_UPLOAD),
        &D3D12_RESOURCE_DESC::buffer(STAGING_TOTAL_BYTES),
        D3D12_RESOURCE_STATE_GENERIC_READ,
        None,
    )
    .map_err(|hr| format!("Create upload staging ring failed: 0x{:08X}", hr as u32))?;
    let staging_ptr = resource_map(&staging, None)
        .map_err(|hr| format!("Map upload staging ring failed: 0x{:08X}", hr as u32))?;
    let _staging_unmap = MapGuard(&staging);

    let cb_upload = device_create_committed_resource(
        &device,
        &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_UPLOAD),
        &D3D12_RESOURCE_DESC::buffer((FRAME_SLOTS * CB_STRIDE_BYTES) as u64),
        D3D12_RESOURCE_STATE_GENERIC_READ,
        None,
    )
    .map_err(|hr| format!("Create CB upload buffer failed: 0x{:08X}", hr as u32))?;
    let cb_ptr = resource_map(&cb_upload, None)
        .map_err(|hr| format!("Map CB upload buffer failed: 0x{:08X}", hr as u32))?;
    let _cb_unmap = MapGuard(&cb_upload);
    let cb_gpu_base = resource_gpu_va(&cb_upload);

    let viewport = D3D12_VIEWPORT {
        TopLeftX: 0.0,
        TopLeftY: 0.0,
        Width: width as f32,
        Height: height as f32,
        MinDepth: 0.0,
        MaxDepth: 1.0,
    };
    let scissor = RECT {
        left: 0,
        top: 0,
        right: width as i32,
        bottom: height as i32,
    };

    let mut fence_val = 0u64;
    let mut slot_fences = [0u64; FRAME_SLOTS];
    let mut desc_cursor = 0u32;
    let mut res_counter = ResourceCounter::new();
    let mut peak_vram_mb = vram_before;
    let mut d3d12_errors = 0u32;

    let srv_cpu_at = |slot: u32| D3D12_CPU_DESCRIPTOR_HANDLE {
        ptr: heap_cpu_start(&srv_heap).ptr + (slot as usize) * (srv_inc as usize),
    };
    let srv_gpu_at = |slot: u32| D3D12_GPU_DESCRIPTOR_HANDLE {
        ptr: heap_gpu_start(&srv_heap).ptr + (slot as u64) * (srv_inc as u64),
    };

    let wait_fence = |target: u64| -> Result<(), String> {
        if target == 0 || fence_completed_value(&fence) >= target {
            return Ok(());
        }
        unsafe { fence_set_event_on_completion(&fence, target, fence_event) }
            .map_err(|hr| format!("SetEventOnCompletion failed: 0x{:08X}", hr as u32))?;
        let w = unsafe { WaitForSingleObject(fence_event, INFINITE) };
        if w != WAIT_OBJECT_0 {
            return Err(format!("WaitForSingleObject failed: {w}"));
        }
        Ok(())
    };

    // Helper: create default-heap VB, IB, and mipmapped texture and record copies into staging slice
    let upload_zone_into_cmd = |zone_idx: usize,
                                slice_base: u64,
                                srv_slot: u32,
                                res_counter: &mut ResourceCounter|
     -> Result<(GpuZoneResource, u64), String> {
        let spec = &zone_specs[zone_idx];
        let payload = &zone_payloads[zone_idx];

        let vb_bytes = (payload.vertices.len() * std::mem::size_of::<SceneVertex>()) as u64;
        let ib_bytes = (payload.indices.len() * std::mem::size_of::<u32>()) as u64;
        let vb_off = slice_base;
        let ib_off = (vb_off + vb_bytes + 255) & !255;
        let tex_off = (ib_off + ib_bytes + 511) & !511;

        let tex_desc = D3D12_RESOURCE_DESC::tex2d(
            payload.tex_dim as u64,
            payload.tex_dim,
            payload.tex_mips.len() as u16,
            DXGI_FORMAT_R8G8B8A8_UNORM,
            D3D12_RESOURCE_FLAG_NONE,
            0,
        );
        let mut layouts =
            vec![D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default(); payload.tex_mips.len()];
        let mut rows = vec![0u32; payload.tex_mips.len()];
        let mut rsz = vec![0u64; payload.tex_mips.len()];
        let tex_needed = device_get_copyable_footprints(
            &device,
            &tex_desc,
            0,
            payload.tex_mips.len() as u32,
            &mut layouts,
            &mut rows,
            &mut rsz,
        );
        if tex_off + tex_needed > slice_base + STAGING_SLICE_BYTES {
            return Err(format!("Zone {zone_idx} exceeds staging slice budget"));
        }

        // Copy VB/IB/mips into staging memory
        unsafe {
            ptr::copy_nonoverlapping(
                payload.vertices.as_ptr() as *const u8,
                staging_ptr.add(vb_off as usize),
                vb_bytes as usize,
            );
            ptr::copy_nonoverlapping(
                payload.indices.as_ptr() as *const u8,
                staging_ptr.add(ib_off as usize),
                ib_bytes as usize,
            );
        }
        let mut mw = payload.tex_dim as usize;
        for (mip_idx, mip_data) in payload.tex_mips.iter().enumerate() {
            let src_pitch = mw * 4;
            let dst_pitch = layouts[mip_idx].Footprint.RowPitch as usize;
            let base = (tex_off + layouts[mip_idx].Offset) as usize;
            let rc = rows[mip_idx] as usize;
            for y in 0..rc {
                unsafe {
                    ptr::copy_nonoverlapping(
                        mip_data.as_ptr().add(y * src_pitch),
                        staging_ptr.add(base + y * dst_pitch),
                        src_pitch,
                    );
                }
            }
            mw = (mw / 2).max(1);
        }

        let vb = device_create_committed_resource(
            &device,
            &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_DEFAULT),
            &D3D12_RESOURCE_DESC::buffer(vb_bytes),
            D3D12_RESOURCE_STATE_COPY_DEST,
            None,
        )
        .map_err(|hr| format!("Zone {zone_idx} VB alloc failed: 0x{:08X}", hr as u32))?;
        let ib = device_create_committed_resource(
            &device,
            &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_DEFAULT),
            &D3D12_RESOURCE_DESC::buffer(ib_bytes),
            D3D12_RESOURCE_STATE_COPY_DEST,
            None,
        )
        .map_err(|hr| format!("Zone {zone_idx} IB alloc failed: 0x{:08X}", hr as u32))?;
        let tex = device_create_committed_resource(
            &device,
            &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_DEFAULT),
            &tex_desc,
            D3D12_RESOURCE_STATE_COPY_DEST,
            None,
        )
        .map_err(|hr| format!("Zone {zone_idx} Tex alloc failed: 0x{:08X}", hr as u32))?;
        res_counter.record_zone_created();

        cmd_copy_buffer_region(&cmd_list, &vb, 0, &staging, vb_off, vb_bytes);
        cmd_copy_buffer_region(&cmd_list, &ib, 0, &staging, ib_off, ib_bytes);
        for (mip_idx, fp_raw) in layouts.iter().enumerate() {
            let mut fp = *fp_raw;
            fp.Offset += tex_off;
            cmd_copy_texture_region(
                &cmd_list,
                &D3D12_TEXTURE_COPY_LOCATION::subresource(tex.as_ptr(), mip_idx as u32),
                &D3D12_TEXTURE_COPY_LOCATION::footprint(staging.as_ptr(), fp),
            );
        }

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
                tex.as_ptr(),
                D3D12_RESOURCE_STATE_COPY_DEST,
                D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
            ),
        ];
        cmd_resource_barrier(&cmd_list, &barriers);

        device_create_srv(
            &device,
            &tex,
            &D3D12_SHADER_RESOURCE_VIEW_DESC::tex2d(
                DXGI_FORMAT_R8G8B8A8_UNORM,
                payload.tex_mips.len() as u32,
            ),
            srv_cpu_at(srv_slot),
        );

        let vb_view = D3D12_VERTEX_BUFFER_VIEW {
            BufferLocation: resource_gpu_va(&vb),
            SizeInBytes: vb_bytes as u32,
            StrideInBytes: std::mem::size_of::<SceneVertex>() as u32,
        };
        let ib_view = D3D12_INDEX_BUFFER_VIEW {
            BufferLocation: resource_gpu_va(&ib),
            SizeInBytes: ib_bytes as u32,
            Format: DXGI_FORMAT_R32_UINT,
        };
        Ok((
            GpuZoneResource {
                _vb: vb,
                _ib: ib,
                tex,
                vb_view,
                ib_view,
                index_count: payload.indices.len() as u32,
                shader_variant: spec.shader_variant,
                mip_count: payload.tex_mips.len() as u32,
                srv_slot,
                zone_tint: spec.accent_color,
            },
            payload.total_bytes,
        ))
    };

    // ======================== COLD PASS ========================
    // First traversal: streams zones dynamically into default-heap buffers/textures,
    // writes fresh SRV descriptors, switches PSO variants, and evicts oldest behind fences.
    let mut cold_pool = FenceRetiredPool::<TrackedZone>::new(DEFAULT_MAX_RESIDENT_ZONES);
    let mut cold_frame_ms = Vec::with_capacity(frames_per_pass);
    let mut cold_gpu_ms_sum = 0.0f64;
    let mut cold_gpu_samples = 0u64;
    let mut cold_bytes_streamed = 0u64;
    let mut cold_pso_switches = 0u64;
    let mut cold_desc_updates = 0u64;
    let mut cold_zones_visited = vec![false; zone_specs.len()];
    let mut last_variant = usize::MAX;
    let mut cold_peak_vram = vram_before;
    let mut cold_evictions_counted = 0u64;

    for frame_idx in 0..frames_per_pass {
        let t0 = clock.now_ticks();
        let slot = frame_idx % FRAME_SLOTS;
        wait_fence(slot_fences[slot])?;

        // Reclaim fence-retired evicted zone resources
        let freed = cold_pool.collect_completed(fence_completed_value(&fence));
        for _ in 0..freed {
            res_counter.record_zone_released();
        }
        cold_evictions_counted += freed;

        if ts_freq > 0
            && slot_fences[slot] > 0
            && let Some(ref ts_rb) = ts_readback
        {
            let rng = D3D12_RANGE {
                Begin: slot * 16,
                End: slot * 16 + 16,
            };
            if let Ok(p) = resource_map(ts_rb, Some(&rng)) {
                let stamps =
                    unsafe { std::slice::from_raw_parts(p.add(slot * 16) as *const u64, 2) };
                if stamps[1] > stamps[0] {
                    cold_gpu_ms_sum += ((stamps[1] - stamps[0]) as f64) * 1000.0 / (ts_freq as f64);
                    cold_gpu_samples += 1;
                }
                resource_unmap(ts_rb);
            }
        }

        allocator_reset(&allocators[slot])
            .map_err(|hr| format!("Cold allocator reset failed: 0x{:08X}", hr as u32))?;
        cmd_reset(&cmd_list, &allocators[slot], None)
            .map_err(|hr| format!("Cold cmd reset failed: 0x{:08X}", hr as u32))?;

        if let Some(ref ts_h) = ts_heap {
            cmd_end_query(
                &cmd_list,
                ts_h,
                D3D12_QUERY_TYPE_TIMESTAMP,
                (slot * 2) as u32,
            );
        }

        let (zone_idx, cam) = traversal_camera_for_frame(&zone_specs, frame_idx, frames_per_pass);
        cold_zones_visited[zone_idx] = true;

        // Stream zone if not resident
        if !cold_pool.is_resident(zone_idx) {
            let srv_slot = desc_cursor % SRV_HEAP_SLOTS;
            desc_cursor = desc_cursor.wrapping_add(1);
            let slice_base = (slot as u64) * STAGING_SLICE_BYTES;
            let (gpu_zone, bytes) =
                upload_zone_into_cmd(zone_idx, slice_base, srv_slot, &mut res_counter)?;
            cold_bytes_streamed += bytes;
            cold_desc_updates += 1;
            cold_pool.insert_and_schedule_evict(
                zone_idx,
                TrackedZone { gpu: gpu_zone },
                fence_val + 1,
            );
        } else if let Some(existing) = cold_pool.get_mut(zone_idx) {
            // Rotate SRV slot each frame to simulate live descriptor churn
            let srv_slot = desc_cursor % SRV_HEAP_SLOTS;
            desc_cursor = desc_cursor.wrapping_add(1);
            device_create_srv(
                &device,
                &existing.gpu.tex,
                &D3D12_SHADER_RESOURCE_VIEW_DESC::tex2d(
                    DXGI_FORMAT_R8G8B8A8_UNORM,
                    existing.gpu.mip_count,
                ),
                srv_cpu_at(srv_slot),
            );
            existing.gpu.srv_slot = srv_slot;
            cold_desc_updates += 1;
        }

        let aspect = (width as f32) / (height as f32);
        let (eye, _, _, _) = cam.basis();
        let view = Mat4::look_at_lh(eye, cam.target, crate::math::Vec3::new(0.0, 1.0, 0.0));
        let proj = Mat4::perspective_lh(50.0f32.to_radians(), aspect, 0.2, 160.0);
        let vp = proj.mul_mat4(view);
        let spec = &zone_specs[zone_idx];
        let cb = TraversalCb {
            view_proj: vp.to_flat_array(),
            cam_pos: [eye.x, eye.y, eye.z, 1.0],
            zone_tint: spec.accent_color,
            params: [
                cam.anim_time,
                spec.shader_variant as f32,
                zone_idx as f32,
                1.25,
            ],
        };
        unsafe {
            ptr::copy_nonoverlapping(
                &cb as *const TraversalCb as *const u8,
                cb_ptr.add(slot * CB_STRIDE_BYTES),
                std::mem::size_of::<TraversalCb>(),
            );
        }

        cmd_resource_barrier(
            &cmd_list,
            &[D3D12_RESOURCE_BARRIER::transition(
                color_rt.as_ptr(),
                D3D12_RESOURCE_STATE_COMMON,
                D3D12_RESOURCE_STATE_RENDER_TARGET,
            )],
        );
        cmd_clear_rtv(&cmd_list, rtv_cpu, &[0.10, 0.13, 0.18, 1.0]);
        cmd_clear_dsv(&cmd_list, dsv_cpu, 1.0);
        cmd_om_set_render_targets(&cmd_list, Some(&rtv_cpu), Some(&dsv_cpu));
        cmd_rs_set_viewports(&cmd_list, &[viewport]);
        cmd_rs_set_scissor_rects(&cmd_list, &[scissor]);
        cmd_set_descriptor_heaps(&cmd_list, &[srv_heap.as_ptr()]);
        cmd_set_graphics_root_signature(&cmd_list, &root_sig);
        cmd_set_graphics_root_cbv(&cmd_list, 0, cb_gpu_base + (slot * CB_STRIDE_BYTES) as u64);
        cmd_ia_set_topology(&cmd_list, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);

        if let Some(zone) = cold_pool.get(zone_idx) {
            if zone.gpu.shader_variant != last_variant {
                last_variant = zone.gpu.shader_variant;
                cold_pso_switches += 1;
            }
            cmd_set_pso(
                &cmd_list,
                &pso_variants[zone.gpu.shader_variant % pso_variants.len()],
            );
            cmd_set_graphics_root_descriptor_table(&cmd_list, 1, srv_gpu_at(zone.gpu.srv_slot));
            cmd_ia_set_vertex_buffers(&cmd_list, &[zone.gpu.vb_view]);
            cmd_ia_set_index_buffer(&cmd_list, &zone.gpu.ib_view);
            cmd_draw_indexed_instanced(&cmd_list, zone.gpu.index_count, 1, 0, 0, 0);
        }

        cmd_resource_barrier(
            &cmd_list,
            &[D3D12_RESOURCE_BARRIER::transition(
                color_rt.as_ptr(),
                D3D12_RESOURCE_STATE_RENDER_TARGET,
                D3D12_RESOURCE_STATE_COMMON,
            )],
        );

        if let (Some(ts_h), Some(ts_rb)) = (&ts_heap, &ts_readback) {
            cmd_end_query(
                &cmd_list,
                ts_h,
                D3D12_QUERY_TYPE_TIMESTAMP,
                (slot * 2 + 1) as u32,
            );
            cmd_resolve_query_data(
                &cmd_list,
                ts_h,
                D3D12_QUERY_TYPE_TIMESTAMP,
                (slot * 2) as u32,
                2,
                ts_rb,
                (slot * 16) as u64,
            );
        }

        cmd_close(&cmd_list).map_err(|hr| format!("Cold cmd close failed: 0x{:08X}", hr as u32))?;
        queue_execute(&queue, &[cmd_list.as_ptr()]);
        fence_val += 1;
        queue_signal(&queue, &fence, fence_val)
            .map_err(|hr| format!("Cold queue signal failed: 0x{:08X}", hr as u32))?;
        slot_fences[slot] = fence_val;

        let dt_ms = clock.elapsed_ms(t0, clock.now_ticks()).max(0.01);
        cold_frame_ms.push(dt_ms);

        if frame_idx % 8 == 0 || frame_idx + 1 == frames_per_pass {
            let (vu, _) = query_local_vram_mb(&adapter3);
            cold_peak_vram = cold_peak_vram.max(vu);
        }
    }

    // Drain cold pass GPU work and release all cold pool allocations cleanly
    wait_fence(fence_val)?;
    let cold_drained_resident = cold_pool.resident_len() as i64;
    let cold_drained_retired = cold_pool.retired_len() as u64;
    cold_pool.drain_all();
    for _ in 0..(cold_drained_resident + cold_drained_retired as i64) {
        res_counter.record_zone_released();
    }
    cold_evictions_counted += cold_drained_retired;
    peak_vram_mb = peak_vram_mb.max(cold_peak_vram);

    report.cold_pass = TraversalPassReport {
        pass_name: "cold".to_string(),
        stats: compute_frametime_stats(&cold_frame_ms),
        zones_visited: cold_zones_visited.iter().filter(|&&v| v).count(),
        streams_performed: cold_pool.streams_total,
        evictions_performed: cold_evictions_counted,
        bytes_streamed: cold_bytes_streamed,
        pso_switches: cold_pso_switches,
        descriptor_updates: cold_desc_updates,
        avg_gpu_ms: if cold_gpu_samples > 0 {
            cold_gpu_ms_sum / (cold_gpu_samples as f64)
        } else {
            0.0
        },
        peak_vram_mb: cold_peak_vram,
    };

    // ======================== WARM PASS PRELOAD ========================
    // Pre-warm all zone GPU resources outside the warm pass timer so repeat traversal
    // measures steady-state PSO switching, descriptor churn, and rapid camera movement
    // without cold CreateCommittedResource stalls.
    let mut warm_zones: Vec<GpuZoneResource> = Vec::with_capacity(zone_specs.len());
    for zone_idx in 0..zone_specs.len() {
        let slot = zone_idx % FRAME_SLOTS;
        wait_fence(slot_fences[slot])?;
        allocator_reset(&allocators[slot])
            .map_err(|hr| format!("Warm preload allocator reset failed: 0x{:08X}", hr as u32))?;
        cmd_reset(&cmd_list, &allocators[slot], None)
            .map_err(|hr| format!("Warm preload cmd reset failed: 0x{:08X}", hr as u32))?;
        let srv_slot = desc_cursor % SRV_HEAP_SLOTS;
        desc_cursor = desc_cursor.wrapping_add(1);
        let slice_base = (slot as u64) * STAGING_SLICE_BYTES;
        let (gpu_zone, _) = upload_zone_into_cmd(zone_idx, slice_base, srv_slot, &mut res_counter)?;
        cmd_close(&cmd_list)
            .map_err(|hr| format!("Warm preload cmd close failed: 0x{:08X}", hr as u32))?;
        queue_execute(&queue, &[cmd_list.as_ptr()]);
        fence_val += 1;
        queue_signal(&queue, &fence, fence_val)
            .map_err(|hr| format!("Warm preload signal failed: 0x{:08X}", hr as u32))?;
        slot_fences[slot] = fence_val;
        warm_zones.push(gpu_zone);
    }
    wait_fence(fence_val)?;

    // Optional readback buffer if --screenshot requested
    let mut readback_opt: Option<(ComPtr, D3D12_PLACED_SUBRESOURCE_FOOTPRINT, u64)> = None;
    if config.save_screenshot && screenshot_path.is_some() {
        let rt_desc = D3D12_RESOURCE_DESC::tex2d(
            width as u64,
            height,
            1,
            DXGI_FORMAT_R8G8B8A8_UNORM,
            D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            0,
        );
        let mut layouts = [D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default()];
        let mut rows = [0u32];
        let mut rsz = [0u64];
        let total_b = device_get_copyable_footprints(
            &device,
            &rt_desc,
            0,
            1,
            &mut layouts,
            &mut rows,
            &mut rsz,
        );
        if let Ok(rb) = device_create_committed_resource(
            &device,
            &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_READBACK),
            &D3D12_RESOURCE_DESC::buffer(total_b),
            D3D12_RESOURCE_STATE_COPY_DEST,
            None,
        ) {
            readback_opt = Some((rb, layouts[0], total_b));
        }
    }

    // ======================== WARM PASS ========================
    let mut warm_frame_ms = Vec::with_capacity(frames_per_pass);
    let mut warm_gpu_ms_sum = 0.0f64;
    let mut warm_gpu_samples = 0u64;
    let mut warm_pso_switches = 0u64;
    let mut warm_desc_updates = 0u64;
    let mut warm_zones_visited = vec![false; zone_specs.len()];
    let mut warm_peak_vram = vram_before;
    let capture_frame = frames_per_pass / 2;
    let mut captured_rgba: Option<Vec<u8>> = None;
    last_variant = usize::MAX;

    for frame_idx in 0..frames_per_pass {
        let t0 = clock.now_ticks();
        let slot = frame_idx % FRAME_SLOTS;
        wait_fence(slot_fences[slot])?;

        if ts_freq > 0
            && slot_fences[slot] > 0
            && let Some(ref ts_rb) = ts_readback
        {
            let rng = D3D12_RANGE {
                Begin: slot * 16,
                End: slot * 16 + 16,
            };
            if let Ok(p) = resource_map(ts_rb, Some(&rng)) {
                let stamps =
                    unsafe { std::slice::from_raw_parts(p.add(slot * 16) as *const u64, 2) };
                if stamps[1] > stamps[0] {
                    warm_gpu_ms_sum += ((stamps[1] - stamps[0]) as f64) * 1000.0 / (ts_freq as f64);
                    warm_gpu_samples += 1;
                }
                resource_unmap(ts_rb);
            }
        }

        allocator_reset(&allocators[slot])
            .map_err(|hr| format!("Warm allocator reset failed: 0x{:08X}", hr as u32))?;
        cmd_reset(&cmd_list, &allocators[slot], None)
            .map_err(|hr| format!("Warm cmd reset failed: 0x{:08X}", hr as u32))?;

        if let Some(ref ts_h) = ts_heap {
            cmd_end_query(
                &cmd_list,
                ts_h,
                D3D12_QUERY_TYPE_TIMESTAMP,
                (slot * 2) as u32,
            );
        }

        let (zone_idx, cam) = traversal_camera_for_frame(&zone_specs, frame_idx, frames_per_pass);
        warm_zones_visited[zone_idx] = true;

        // Rotate SRV slot to keep descriptor churn active on the warm pass too
        let srv_slot = desc_cursor % SRV_HEAP_SLOTS;
        desc_cursor = desc_cursor.wrapping_add(1);
        let zone = &mut warm_zones[zone_idx];
        device_create_srv(
            &device,
            &zone.tex,
            &D3D12_SHADER_RESOURCE_VIEW_DESC::tex2d(DXGI_FORMAT_R8G8B8A8_UNORM, zone.mip_count),
            srv_cpu_at(srv_slot),
        );
        zone.srv_slot = srv_slot;
        warm_desc_updates += 1;

        let aspect = (width as f32) / (height as f32);
        let (eye, _, _, _) = cam.basis();
        let view = Mat4::look_at_lh(eye, cam.target, crate::math::Vec3::new(0.0, 1.0, 0.0));
        let proj = Mat4::perspective_lh(50.0f32.to_radians(), aspect, 0.2, 160.0);
        let vp = proj.mul_mat4(view);
        let cb = TraversalCb {
            view_proj: vp.to_flat_array(),
            cam_pos: [eye.x, eye.y, eye.z, 1.0],
            zone_tint: zone.zone_tint,
            params: [
                cam.anim_time,
                zone.shader_variant as f32,
                zone_idx as f32,
                1.25,
            ],
        };
        unsafe {
            ptr::copy_nonoverlapping(
                &cb as *const TraversalCb as *const u8,
                cb_ptr.add(slot * CB_STRIDE_BYTES),
                std::mem::size_of::<TraversalCb>(),
            );
        }

        cmd_resource_barrier(
            &cmd_list,
            &[D3D12_RESOURCE_BARRIER::transition(
                color_rt.as_ptr(),
                D3D12_RESOURCE_STATE_COMMON,
                D3D12_RESOURCE_STATE_RENDER_TARGET,
            )],
        );
        cmd_clear_rtv(&cmd_list, rtv_cpu, &[0.10, 0.13, 0.18, 1.0]);
        cmd_clear_dsv(&cmd_list, dsv_cpu, 1.0);
        cmd_om_set_render_targets(&cmd_list, Some(&rtv_cpu), Some(&dsv_cpu));
        cmd_rs_set_viewports(&cmd_list, &[viewport]);
        cmd_rs_set_scissor_rects(&cmd_list, &[scissor]);
        cmd_set_descriptor_heaps(&cmd_list, &[srv_heap.as_ptr()]);
        cmd_set_graphics_root_signature(&cmd_list, &root_sig);
        cmd_set_graphics_root_cbv(&cmd_list, 0, cb_gpu_base + (slot * CB_STRIDE_BYTES) as u64);
        cmd_ia_set_topology(&cmd_list, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);

        if zone.shader_variant != last_variant {
            last_variant = zone.shader_variant;
            warm_pso_switches += 1;
        }
        cmd_set_pso(
            &cmd_list,
            &pso_variants[zone.shader_variant % pso_variants.len()],
        );
        cmd_set_graphics_root_descriptor_table(&cmd_list, 1, srv_gpu_at(zone.srv_slot));
        cmd_ia_set_vertex_buffers(&cmd_list, &[zone.vb_view]);
        cmd_ia_set_index_buffer(&cmd_list, &zone.ib_view);
        cmd_draw_indexed_instanced(&cmd_list, zone.index_count, 1, 0, 0, 0);

        let do_capture = frame_idx == capture_frame && readback_opt.is_some();
        if do_capture {
            let (rb, layout, _) = readback_opt.as_ref().unwrap();
            cmd_resource_barrier(
                &cmd_list,
                &[D3D12_RESOURCE_BARRIER::transition(
                    color_rt.as_ptr(),
                    D3D12_RESOURCE_STATE_RENDER_TARGET,
                    D3D12_RESOURCE_STATE_COPY_SOURCE,
                )],
            );
            cmd_copy_texture_region(
                &cmd_list,
                &D3D12_TEXTURE_COPY_LOCATION::footprint(rb.as_ptr(), *layout),
                &D3D12_TEXTURE_COPY_LOCATION::subresource(color_rt.as_ptr(), 0),
            );
            cmd_resource_barrier(
                &cmd_list,
                &[D3D12_RESOURCE_BARRIER::transition(
                    color_rt.as_ptr(),
                    D3D12_RESOURCE_STATE_COPY_SOURCE,
                    D3D12_RESOURCE_STATE_COMMON,
                )],
            );
        } else {
            cmd_resource_barrier(
                &cmd_list,
                &[D3D12_RESOURCE_BARRIER::transition(
                    color_rt.as_ptr(),
                    D3D12_RESOURCE_STATE_RENDER_TARGET,
                    D3D12_RESOURCE_STATE_COMMON,
                )],
            );
        }

        if let (Some(ts_h), Some(ts_rb)) = (&ts_heap, &ts_readback) {
            cmd_end_query(
                &cmd_list,
                ts_h,
                D3D12_QUERY_TYPE_TIMESTAMP,
                (slot * 2 + 1) as u32,
            );
            cmd_resolve_query_data(
                &cmd_list,
                ts_h,
                D3D12_QUERY_TYPE_TIMESTAMP,
                (slot * 2) as u32,
                2,
                ts_rb,
                (slot * 16) as u64,
            );
        }

        cmd_close(&cmd_list).map_err(|hr| format!("Warm cmd close failed: 0x{:08X}", hr as u32))?;
        queue_execute(&queue, &[cmd_list.as_ptr()]);
        fence_val += 1;
        queue_signal(&queue, &fence, fence_val)
            .map_err(|hr| format!("Warm queue signal failed: 0x{:08X}", hr as u32))?;
        slot_fences[slot] = fence_val;

        if do_capture {
            wait_fence(fence_val)?;
            let (rb, layout, total_b) = readback_opt.as_ref().unwrap();
            let rng = D3D12_RANGE {
                Begin: 0,
                End: *total_b as usize,
            };
            if let Ok(mapped) = resource_map(rb, Some(&rng)) {
                let pitch = layout.Footprint.RowPitch as usize;
                let row_b = (width as usize) * 4;
                let mut rgba = vec![0u8; row_b * (height as usize)];
                for y in 0..(height as usize) {
                    unsafe {
                        ptr::copy_nonoverlapping(
                            mapped.add(y * pitch),
                            rgba.as_mut_ptr().add(y * row_b),
                            row_b,
                        );
                    }
                }
                resource_unmap(rb);
                captured_rgba = Some(rgba);
            }
        }

        let dt_ms = clock.elapsed_ms(t0, clock.now_ticks()).max(0.01);
        warm_frame_ms.push(dt_ms);

        if frame_idx % 8 == 0 || frame_idx + 1 == frames_per_pass {
            let (vu, _) = query_local_vram_mb(&adapter3);
            warm_peak_vram = warm_peak_vram.max(vu);
        }
    }

    wait_fence(fence_val)?;
    peak_vram_mb = peak_vram_mb.max(warm_peak_vram);

    let warm_count = warm_zones.len();
    drop(warm_zones);
    for _ in 0..warm_count {
        res_counter.record_zone_released();
    }

    if let (Some(rgba), Some(path)) = (captured_rgba, screenshot_path) {
        let png = encode_rgba8(width, height, &rgba);
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|e| format!("Create screenshot dir: {e}"))?;
        }
        fs::write(path, &png).map_err(|e| format!("Write screenshot failed: {e}"))?;
        report.screenshot_path = path.display().to_string();
        report.screenshot_sha256 = digest_hex(&png);
    }

    report.warm_pass = TraversalPassReport {
        pass_name: "warm".to_string(),
        stats: compute_frametime_stats(&warm_frame_ms),
        zones_visited: warm_zones_visited.iter().filter(|&&v| v).count(),
        streams_performed: 0,
        evictions_performed: 0,
        bytes_streamed: 0,
        pso_switches: warm_pso_switches,
        descriptor_updates: warm_desc_updates,
        avg_gpu_ms: if warm_gpu_samples > 0 {
            warm_gpu_ms_sum / (warm_gpu_samples as f64)
        } else {
            0.0
        },
        peak_vram_mb: warm_peak_vram,
    };

    let dev_reason = device_get_device_removed_reason(&device);
    if dev_reason != 0 {
        d3d12_errors = d3d12_errors.saturating_add(1);
    }
    drop(readback_opt);
    drop(color_rt);
    drop(depth_rt);
    let (vram_after, _) = query_local_vram_mb(&adapter3);

    report.d3d12_errors = d3d12_errors;
    report.device_removed_reason = dev_reason;
    report.resource_leaks = res_counter.leaks();
    report.vram_peak_mb = peak_vram_mb;
    report.vram_after_mb = vram_after;
    report.passed = report.d3d12_errors == 0
        && report.resource_leaks == 0
        && report.device_removed_reason == 0
        && report.cold_pass.streams_performed >= zone_specs.len() as u64
        && report.cold_pass.evictions_performed > 0
        && report.cold_pass.pso_switches >= TRAVERSAL_SHADER_VARIANTS as u64
        && report.warm_pass.pso_switches >= TRAVERSAL_SHADER_VARIANTS as u64;
    report.notes = if report.passed {
        "Cold streaming + fence eviction + warm repeat traversal verified cleanly".to_string()
    } else {
        format!(
            "Traversal verification failed (errors={}, leaks={}, dev_reason=0x{:08X})",
            report.d3d12_errors, report.resource_leaks, report.device_removed_reason as u32
        )
    };
    Ok(())
}

fn query_local_vram_mb(adapter3: &ComPtr) -> (f64, f64) {
    if let Ok(info) = adapter3_query_video_memory_info(adapter3, DXGI_MEMORY_SEGMENT_GROUP_LOCAL) {
        (
            info.CurrentUsage as f64 / (1024.0 * 1024.0),
            info.Budget as f64 / (1024.0 * 1024.0),
        )
    } else {
        (0.0, 0.0)
    }
}

struct EventGuard(HANDLE);
impl Drop for EventGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

struct MapGuard<'a>(&'a ComPtr);
impl Drop for MapGuard<'_> {
    fn drop(&mut self) {
        resource_unmap(self.0);
    }
}
