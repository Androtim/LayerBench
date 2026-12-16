//! Suite 06 & Live D3D12 3D Renderer:
//! Uploads procedural meshes and mipmapped textures to D3D12, renders shadow + sky + PBR scene,
//! performs GPU readback, verifies SSIM >= 0.990 against the deterministic CPU reference,
//! and writes `layerbench_frame.png`. Also powers real-time `--interactive` SwapChain rendering.

use super::dx12::*;
use super::ffi::{
    CloseHandle, CreateEventW, HANDLE, HWND, INFINITE, QpcClock, RECT, WAIT_OBJECT_0,
    WaitForSingleObject,
};
use crate::json::JsonValue;
use crate::pak::{
    AssetPack, MeshSubRange, ProceduralMeshBundle, ProceduralTexture, SceneVertex,
    decode_mesh_bundle, decode_texture,
};
use crate::platform::{ScreenshotMeta, SuiteResult};
use crate::png::encode_rgba8;
use crate::scene::{
    CameraParams, FrameConstants, SCENE_HEIGHT, SCENE_HLSL_SOURCE, SCENE_WIDTH, SHADOW_SIZE,
    SceneTextures, build_frame_constants, model_matrix_for_range, render_reference_scene,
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
) -> SuiteResult {
    let clock = QpcClock::new();
    let t0 = clock.now_ticks();

    let Some(pak) = pak else {
        let elapsed_ms = clock.elapsed_ms(t0, clock.now_ticks());
        let mut d = JsonValue::object();
        d.push_field("error", JsonValue::from("PAK missing"));
        return SuiteResult {
            id: "06_3d_scene_rendering",
            name: "3D PBR Scene & SSIM Verification",
            passed: false,
            duration_ms: elapsed_ms,
            summary: "PAK unavailable".to_string(),
            details: d,
        };
    };

    match run_inner(pak, screenshot_path, screenshot_meta) {
        Ok((summary, details)) => SuiteResult {
            id: "06_3d_scene_rendering",
            name: "3D PBR Scene & SSIM Verification",
            passed: true,
            duration_ms: clock.elapsed_ms(t0, clock.now_ticks()),
            summary,
            details,
        },
        Err(err) => {
            let mut details = JsonValue::object();
            details.push_field("error", JsonValue::from(err.clone()));
            SuiteResult {
                id: "06_3d_scene_rendering",
                name: "3D PBR Scene & SSIM Verification",
                passed: false,
                duration_ms: clock.elapsed_ms(t0, clock.now_ticks()),
                summary: err,
                details,
            }
        }
    }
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

fn run_inner(
    pak: &AssetPack,
    screenshot_path: &Path,
    screenshot_meta: &mut ScreenshotMeta,
) -> Result<(String, JsonValue), String> {
    let assets = SceneAssets::from_pak(pak)?;
    let cam = CameraParams::default();

    let mut renderer = D3d12SceneRenderer::new_offscreen(&assets, SCENE_WIDTH, SCENE_HEIGHT)?;
    let gpu_rgba = renderer.render_offscreen_and_readback(&cam)?;

    let textures = SceneTextures {
        courtyard_albedo: &assets.ca,
        courtyard_normal: &assets.cn,
        bronze_albedo: &assets.ba,
        bronze_normal: &assets.bn,
    };
    let ref_rgba = render_reference_scene(SCENE_WIDTH, SCENE_HEIGHT, &assets.mesh, &textures, &cam);

    let ssim = compute_rgba_ssim(SCENE_WIDTH, SCENE_HEIGHT, &gpu_rgba, &ref_rgba);

    // Always write the rendered GPU frame PNG so user/orchestrator can visually inspect it
    let png_bytes = encode_rgba8(SCENE_WIDTH, SCENE_HEIGHT, &gpu_rgba);
    if let Some(parent) = screenshot_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| format!("Failed creating screenshot dir: {e}"))?;
    }
    fs::write(screenshot_path, &png_bytes)
        .map_err(|e| format!("Failed writing {}: {e}", screenshot_path.display()))?;
    let png_sha = digest_hex(&png_bytes);

    *screenshot_meta = ScreenshotMeta {
        path: screenshot_path.display().to_string(),
        width: SCENE_WIDTH,
        height: SCENE_HEIGHT,
        sha256: png_sha.clone(),
        ssim,
    };

    if ssim < 0.990 {
        return Err(format!("SSIM {ssim:.4} below 0.990 threshold"));
    }

    let mut details = JsonValue::object();
    details.push_field("width", JsonValue::from(SCENE_WIDTH));
    details.push_field("height", JsonValue::from(SCENE_HEIGHT));
    details.push_field(
        "vertices_uploaded",
        JsonValue::from(assets.mesh.vertices.len()),
    );
    details.push_field(
        "indices_uploaded",
        JsonValue::from(assets.mesh.indices.len()),
    );
    details.push_field("ssim", JsonValue::from(ssim));
    details.push_field("png_bytes", JsonValue::from(png_bytes.len()));
    details.push_field("png_sha256", JsonValue::from(png_sha.clone()));

    let summary = format!(
        "1280x720 D3D12 render+readback, SSIM={ssim:.4}, PNG={} KiB",
        png_bytes.len() / 1024
    );
    Ok((summary, details))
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
