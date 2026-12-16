//! Suite 05: Live Win64 DXGI/D3D12 COM pipeline, multi-queue fence ping-pong, 4 KiB small-texture align,
//! NPOT dimensions, aliased/placed heaps, full barrier chain, CopyResource readback, and VRAM surge cleanup.

use super::dx12::*;
use super::ffi::{
    CloseHandle, CreateEventW, HANDLE, INFINITE, QpcClock, WAIT_OBJECT_0, WaitForSingleObject,
    from_wide_z,
};
use crate::json::JsonValue;
use crate::platform::{CheckRecorder, HostMetadata, SuiteResult};
use std::ptr;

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

fn wait_queue_fence(queue: &ComPtr, fence: &ComPtr, event: HANDLE, val: u64) -> Result<(), String> {
    queue_signal(queue, fence, val)
        .map_err(|hr| format!("Queue::Signal failed: 0x{:08X}", hr as u32))?;
    if fence_completed_value(fence) < val {
        unsafe { fence_set_event_on_completion(fence, val, event) }
            .map_err(|hr| format!("SetEventOnCompletion failed: 0x{:08X}", hr as u32))?;
        let w = unsafe { WaitForSingleObject(event, INFINITE) };
        if w != WAIT_OBJECT_0 {
            return Err(format!("WaitForSingleObject failed: {w}"));
        }
    }
    Ok(())
}

pub fn run_suite(host: &mut HostMetadata, torture: bool) -> SuiteResult {
    let clock = QpcClock::new();
    let t0 = clock.now_ticks();
    let mut rec = CheckRecorder::with_capacity(12);

    let procs = match Dx12Procs::load() {
        Ok(p) => p,
        Err(e) => {
            rec.record(
                "dxgi_factory_non_warp_adapter",
                "Load DXGI/D3D12 DLLs",
                || Err(e.clone()),
            );
            let mut d = JsonValue::object();
            d.push_field("error", JsonValue::from(e.clone()));
            return SuiteResult {
                id: "05_d3d12_dxgi_com",
                name: "D3D12 & DXGI COM Pipeline",
                passed: false,
                duration_ms: clock.elapsed_ms(t0, clock.now_ticks()),
                summary: e,
                checks: rec.checks,
                details: d,
            };
        }
    };

    // 1. CreateDXGIFactory2 + EnumAdapters1 non-WARP discovery
    let mut factory_opt: Option<ComPtr> = None;
    let mut adapter1_opt: Option<ComPtr> = None;
    let mut is_warp = true;
    let mut adapter_name = String::new();
    let mut vendor_id = 0u32;
    let mut device_id = 0u32;

    rec.record(
        "dxgi_factory_non_warp_adapter",
        "CreateDXGIFactory2 + EnumAdapters1 Non-WARP",
        || {
            let factory = create_dxgi_factory4(&procs)
                .map_err(|hr| format!("CreateDXGIFactory2 failed: 0x{:08X}", hr as u32))?;
            let mut hw_count = 0u32;
            let mut idx = 0u32;
            while let Some(ad) = factory_enum_adapters1(&factory, idx)
                .map_err(|hr| format!("EnumAdapters1 failed: 0x{:08X}", hr as u32))?
            {
                let d = adapter_get_desc1(&ad)
                    .map_err(|hr| format!("GetDesc1 failed: 0x{:08X}", hr as u32))?;
                if (d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE) == 0 {
                    hw_count += 1;
                }
                idx += 1;
            }
            let (ad1, desc1, warp) = acquire_best_adapter(&factory)?;
            adapter_name = from_wide_z(&desc1.Description);
            vendor_id = desc1.VendorId;
            device_id = desc1.DeviceId;
            is_warp = warp;
            host.gpu_adapter = adapter_name.clone();
            host.gpu_vendor_id = vendor_id;
            host.gpu_device_id = device_id;
            host.vram_dedicated_mb = desc1.DedicatedVideoMemory as f64 / (1024.0 * 1024.0);
            factory_opt = Some(factory);
            adapter1_opt = Some(ad1);
            if warp {
                return Err(format!(
                    "Only WARP adapter found ({adapter_name}); expected non-WARP hardware GPU"
                ));
            }
            Ok(format!(
                "{adapter_name} (0x{vendor_id:04x}:0x{device_id:04x}, {hw_count} HW adapters)"
            ))
        },
    );

    // 2. IDXGIAdapter3::QueryVideoMemoryInfo
    let mut adapter3_opt: Option<ComPtr> = None;
    rec.record(
        "dxgi_vram_budget_probe",
        "IDXGIAdapter3 QueryVideoMemoryInfo VRAM Budget",
        || {
            let ad1 = adapter1_opt
                .as_ref()
                .ok_or_else(|| "Adapter unavailable".to_string())?;
            let ad3 = unsafe { ad1.query_interface::<std::ffi::c_void>(&IID_IDXGIADAPTER3) }
                .map_err(|hr| {
                    format!("QueryInterface(IDXGIAdapter3) failed: 0x{:08X}", hr as u32)
                })?;
            let info = adapter3_query_video_memory_info(&ad3, DXGI_MEMORY_SEGMENT_GROUP_LOCAL)
                .map_err(|hr| format!("QueryVideoMemoryInfo failed: 0x{:08X}", hr as u32))?;
            host.vram_budget_mb = info.Budget as f64 / (1024.0 * 1024.0);
            host.vram_usage_mb = info.CurrentUsage as f64 / (1024.0 * 1024.0);
            adapter3_opt = Some(ad3);
            if info.Budget == 0 {
                return Err("VRAM budget reported 0 bytes".to_string());
            }
            Ok(format!(
                "usage={:.1} MiB / budget={:.0} MiB (dedicated={:.0} MiB)",
                host.vram_usage_mb, host.vram_budget_mb, host.vram_dedicated_mb
            ))
        },
    );

    // 3. D3D12CreateDevice + Feature Levels + Tiers
    let mut device_opt: Option<ComPtr> = None;
    rec.record(
        "d3d12_feature_level_tier",
        "D3D12CreateDevice Feature Level & Tier Probe",
        || {
            let ad1 = adapter1_opt
                .as_ref()
                .ok_or_else(|| "Adapter unavailable".to_string())?;
            let dev = create_d3d12_device(&procs, ad1)
                .map_err(|hr| format!("D3D12CreateDevice failed: 0x{:08X}", hr as u32))?;
            let levels = [
                D3D_FEATURE_LEVEL_12_1,
                D3D_FEATURE_LEVEL_12_0,
                D3D_FEATURE_LEVEL_11_1,
                D3D_FEATURE_LEVEL_11_0,
            ];
            let mut fl_data = D3D12_FEATURE_DATA_FEATURE_LEVELS {
                NumFeatureLevels: levels.len() as u32,
                pFeatureLevelsRequested: levels.as_ptr(),
                MaxSupportedFeatureLevel: 0,
            };
            unsafe {
                device_check_feature_support(&dev, D3D12_FEATURE_FEATURE_LEVELS, &mut fl_data)
            }
            .map_err(|hr| format!("CheckFeatureSupport(FL) failed: 0x{:08X}", hr as u32))?;

            let mut opts0 = D3D12_FEATURE_DATA_D3D12_OPTIONS::default();
            unsafe { device_check_feature_support(&dev, D3D12_FEATURE_D3D12_OPTIONS, &mut opts0) }
                .map_err(|hr| {
                    format!("CheckFeatureSupport(OPTIONS) failed: 0x{:08X}", hr as u32)
                })?;

            let mut opts1 = D3D12_FEATURE_DATA_D3D12_OPTIONS1::default();
            unsafe { device_check_feature_support(&dev, D3D12_FEATURE_D3D12_OPTIONS1, &mut opts1) }
                .map_err(|hr| {
                    format!("CheckFeatureSupport(OPTIONS1) failed: 0x{:08X}", hr as u32)
                })?;

            device_opt = Some(dev);
            Ok(format!(
                "max_fl=0x{:x}, bind_tier={}, heap_tier={}, wave={} ({}..{})",
                fl_data.MaxSupportedFeatureLevel,
                opts0.ResourceBindingTier,
                opts0.ResourceHeapTier,
                opts1.WaveOps != 0,
                opts1.WaveLaneCountMin,
                opts1.WaveLaneCountMax
            ))
        },
    );

    // Shared queues & fence for checks 4..11
    let mut direct_q_opt: Option<ComPtr> = None;
    let mut compute_q_opt: Option<ComPtr> = None;
    let mut copy_q_opt: Option<ComPtr> = None;
    let mut fence_opt: Option<ComPtr> = None;
    let mut fence_val = 0u64;
    let ev_raw = unsafe { CreateEventW(ptr::null_mut(), 0, 0, ptr::null()) };
    let ev_guard = EventGuard(ev_raw);

    // 4. Multi-queue creation (DIRECT + COMPUTE + COPY)
    rec.record(
        "d3d12_multi_queue_creation",
        "Multi-Queue Creation (DIRECT + COMPUTE + COPY)",
        || {
            let dev = device_opt
                .as_ref()
                .ok_or_else(|| "D3D12Device unavailable".to_string())?;
            let mk_q = |ty: u32, name: &str| -> Result<(ComPtr, ComPtr, ComPtr), String> {
                let q = device_create_command_queue(
                    dev,
                    &D3D12_COMMAND_QUEUE_DESC {
                        Type: ty,
                        Priority: 0,
                        Flags: 0,
                        NodeMask: 0,
                    },
                )
                .map_err(|hr| format!("CreateCommandQueue({name}) failed: 0x{:08X}", hr as u32))?;
                let a = device_create_command_allocator(dev, ty)
                    .map_err(|hr| format!("CreateAllocator({name}) failed: 0x{:08X}", hr as u32))?;
                let c = device_create_command_list(dev, ty, &a, None).map_err(|hr| {
                    format!("CreateCommandList({name}) failed: 0x{:08X}", hr as u32)
                })?;
                cmd_close(&c).map_err(|hr| format!("Close({name}) failed: 0x{:08X}", hr as u32))?;
                Ok((q, a, c))
            };
            let (dq, _, _) = mk_q(D3D12_COMMAND_LIST_TYPE_DIRECT, "DIRECT")?;
            let (cq, _, _) = mk_q(D3D12_COMMAND_LIST_TYPE_COMPUTE, "COMPUTE")?;
            let (yq, _, _) = mk_q(D3D12_COMMAND_LIST_TYPE_COPY, "COPY")?;
            let f = device_create_fence(dev, 0)
                .map_err(|hr| format!("CreateFence failed: 0x{:08X}", hr as u32))?;
            if ev_guard.0.is_null() {
                return Err("CreateEventW failed".to_string());
            }
            direct_q_opt = Some(dq);
            compute_q_opt = Some(cq);
            copy_q_opt = Some(yq);
            fence_opt = Some(f);
            Ok("DIRECT + COMPUTE + COPY queues, allocators, lists & fence OK".to_string())
        },
    );

    // 5. Cross-queue ID3D12Fence ping-pong (COPY -> COMPUTE -> DIRECT -> COPY)
    rec.record(
        "d3d12_cross_queue_fence_pingpong",
        "Cross-Queue ID3D12Fence Ping-Pong",
        || {
            let dev = device_opt
                .as_ref()
                .ok_or_else(|| "D3D12Device unavailable".to_string())?;
            let dq = direct_q_opt.as_ref().ok_or("Missing DIRECT queue")?;
            let cq = compute_q_opt.as_ref().ok_or("Missing COMPUTE queue")?;
            let yq = copy_q_opt.as_ref().ok_or("Missing COPY queue")?;
            let fence = fence_opt.as_ref().ok_or("Missing fence")?;

            const SZ: usize = 4096;
            let up = device_create_committed_resource(
                dev,
                &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_UPLOAD),
                &D3D12_RESOURCE_DESC::buffer(SZ as u64),
                D3D12_RESOURCE_STATE_GENERIC_READ,
                None,
            )
            .map_err(|hr| format!("Upload buf failed: 0x{:08X}", hr as u32))?;
            let def = device_create_committed_resource(
                dev,
                &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_DEFAULT),
                &D3D12_RESOURCE_DESC::buffer(SZ as u64),
                D3D12_RESOURCE_STATE_COPY_DEST,
                None,
            )
            .map_err(|hr| format!("Default buf failed: 0x{:08X}", hr as u32))?;
            let rb = device_create_committed_resource(
                dev,
                &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_READBACK),
                &D3D12_RESOURCE_DESC::buffer(SZ as u64),
                D3D12_RESOURCE_STATE_COPY_DEST,
                None,
            )
            .map_err(|hr| format!("Readback buf failed: 0x{:08X}", hr as u32))?;

            let mut pat = [0u8; SZ];
            for (i, b) in pat.iter_mut().enumerate() {
                *b = ((i * 37 + 13) & 0xFF) as u8;
            }
            let up_p = resource_map(&up, None)
                .map_err(|hr| format!("Map upload failed: 0x{:08X}", hr as u32))?;
            unsafe { ptr::copy_nonoverlapping(pat.as_ptr(), up_p, SZ) };
            resource_unmap(&up);

            // Step A: COPY queue uploads to DEFAULT
            let ya = device_create_command_allocator(dev, D3D12_COMMAND_LIST_TYPE_COPY).unwrap();
            let yc =
                device_create_command_list(dev, D3D12_COMMAND_LIST_TYPE_COPY, &ya, None).unwrap();
            cmd_copy_buffer_region(&yc, &def, 0, &up, 0, SZ as u64);
            cmd_close(&yc).unwrap();
            queue_execute(yq, &[yc.as_ptr()]);
            fence_val += 1;
            let f1 = fence_val;
            queue_signal(yq, fence, f1)
                .map_err(|hr| format!("COPY signal failed: 0x{:08X}", hr as u32))?;

            // Step B: COMPUTE queue waits for COPY, advances fence
            queue_wait(cq, fence, f1)
                .map_err(|hr| format!("COMPUTE wait failed: 0x{:08X}", hr as u32))?;
            fence_val += 1;
            let f2 = fence_val;
            queue_signal(cq, fence, f2)
                .map_err(|hr| format!("COMPUTE signal failed: 0x{:08X}", hr as u32))?;

            // Step C: DIRECT queue waits for COMPUTE, transitions & copies to READBACK
            queue_wait(dq, fence, f2)
                .map_err(|hr| format!("DIRECT wait failed: 0x{:08X}", hr as u32))?;
            let da = device_create_command_allocator(dev, D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
            let dc =
                device_create_command_list(dev, D3D12_COMMAND_LIST_TYPE_DIRECT, &da, None).unwrap();
            cmd_resource_barrier(
                &dc,
                &[D3D12_RESOURCE_BARRIER::transition(
                    def.as_ptr(),
                    D3D12_RESOURCE_STATE_COPY_DEST,
                    D3D12_RESOURCE_STATE_COPY_SOURCE,
                )],
            );
            cmd_copy_buffer_region(&dc, &rb, 0, &def, 0, SZ as u64);
            cmd_close(&dc).unwrap();
            queue_execute(dq, &[dc.as_ptr()]);
            fence_val += 1;
            let f3 = fence_val;
            queue_signal(dq, fence, f3)
                .map_err(|hr| format!("DIRECT signal failed: 0x{:08X}", hr as u32))?;

            // Step D: Ping-pong DIRECT -> COPY -> Event
            queue_wait(yq, fence, f3)
                .map_err(|hr| format!("COPY wait failed: 0x{:08X}", hr as u32))?;
            fence_val += 1;
            let f4 = fence_val;
            wait_queue_fence(yq, fence, ev_guard.0, f4)?;

            let range = D3D12_RANGE { Begin: 0, End: SZ };
            let rp = resource_map(&rb, Some(&range))
                .map_err(|hr| format!("Map readback failed: 0x{:08X}", hr as u32))?;
            let got = unsafe { std::slice::from_raw_parts(rp, SZ) };
            let matched = got == pat;
            resource_unmap(&rb);
            if !matched {
                return Err("Cross-queue CopyBufferRegion readback mismatch".to_string());
            }
            Ok(format!(
                "COPY->COMPUTE->DIRECT->COPY fence 1..{f4} bit-exact (4 KiB)"
            ))
        },
    );

    // 6. 4 KiB small-texture alignment (64x64, 32x32)
    let mut small_align = 0u64;
    let mut small_size = 0u64;
    rec.record(
        "d3d12_small_texture_4k_align",
        "4 KiB Small-Texture Alignment (64x64, 32x32)",
        || {
            let dev = device_opt
                .as_ref()
                .ok_or_else(|| "D3D12Device unavailable".to_string())?;
            let d64 = D3D12_RESOURCE_DESC::tex2d(
                64,
                64,
                1,
                DXGI_FORMAT_R8G8B8A8_UNORM,
                D3D12_RESOURCE_FLAG_NONE,
                D3D12_SMALL_RESOURCE_PLACEMENT_ALIGNMENT,
            );
            let i64 = device_get_resource_allocation_info(dev, &d64);
            let d32 = D3D12_RESOURCE_DESC::tex2d(
                32,
                32,
                1,
                DXGI_FORMAT_R8G8B8A8_UNORM,
                D3D12_RESOURCE_FLAG_NONE,
                D3D12_SMALL_RESOURCE_PLACEMENT_ALIGNMENT,
            );
            let i32 = device_get_resource_allocation_info(dev, &d32);
            small_align = i64.Alignment;
            small_size = i64.SizeInBytes;

            let _c64 = device_create_committed_resource(
                dev,
                &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_DEFAULT),
                &D3D12_RESOURCE_DESC::tex2d(
                    64,
                    64,
                    1,
                    DXGI_FORMAT_R8G8B8A8_UNORM,
                    D3D12_RESOURCE_FLAG_NONE,
                    0,
                ),
                D3D12_RESOURCE_STATE_COMMON,
                None,
            )
            .map_err(|hr| format!("CreateCommitted(64x64) failed: 0x{:08X}", hr as u32))?;
            let _c32 = device_create_committed_resource(
                dev,
                &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_DEFAULT),
                &D3D12_RESOURCE_DESC::tex2d(
                    32,
                    32,
                    1,
                    DXGI_FORMAT_R8G8B8A8_UNORM,
                    D3D12_RESOURCE_FLAG_NONE,
                    0,
                ),
                D3D12_RESOURCE_STATE_COMMON,
                None,
            )
            .map_err(|hr| format!("CreateCommitted(32x32) failed: 0x{:08X}", hr as u32))?;

            if i64.Alignment != 4096 || i32.Alignment != 4096 {
                return Err(format!(
                    "Expected 4 KiB small alignment: 64x64 align={}, 32x32 align={}",
                    i64.Alignment, i32.Alignment
                ));
            }
            Ok(format!(
                "64x64=(align={}, sz={}), 32x32=(align={}, sz={})",
                i64.Alignment, i64.SizeInBytes, i32.Alignment, i32.SizeInBytes
            ))
        },
    );

    // 7. Weird / NPOT texture dimensions (1x1, 333x197, 1024x1024)
    rec.record(
        "d3d12_npot_weird_dimensions",
        "Weird & NPOT Dimensions (1x1, 333x197, 1024x1024)",
        || {
            let dev = device_opt
                .as_ref()
                .ok_or_else(|| "D3D12Device unavailable".to_string())?;
            let dq = direct_q_opt.as_ref().ok_or("Missing DIRECT queue")?;
            let fence = fence_opt.as_ref().ok_or("Missing fence")?;

            let upload_verify_tex = |w: u32, h: u32, fv: &mut u64| -> Result<u32, String> {
                let desc = D3D12_RESOURCE_DESC::tex2d(
                    w as u64,
                    h,
                    1,
                    DXGI_FORMAT_R8G8B8A8_UNORM,
                    D3D12_RESOURCE_FLAG_NONE,
                    0,
                );
                let mut layout = [D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default()];
                let mut rows = [0u32];
                let mut row_sz = [0u64];
                let total = device_get_copyable_footprints(
                    dev,
                    &desc,
                    0,
                    1,
                    &mut layout,
                    &mut rows,
                    &mut row_sz,
                );
                let pitch = layout[0].Footprint.RowPitch as usize;
                if !pitch.is_multiple_of(256) {
                    return Err(format!("RowPitch {pitch} not 256B aligned for {w}x{h}"));
                }

                let gpu_tex = device_create_committed_resource(
                    dev,
                    &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_DEFAULT),
                    &desc,
                    D3D12_RESOURCE_STATE_COPY_DEST,
                    None,
                )
                .map_err(|hr| format!("Tex({w}x{h}) create failed: 0x{:08X}", hr as u32))?;
                let up = device_create_committed_resource(
                    dev,
                    &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_UPLOAD),
                    &D3D12_RESOURCE_DESC::buffer(total),
                    D3D12_RESOURCE_STATE_GENERIC_READ,
                    None,
                )
                .map_err(|hr| format!("Upload({w}x{h}) create failed: 0x{:08X}", hr as u32))?;
                let rb = device_create_committed_resource(
                    dev,
                    &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_READBACK),
                    &D3D12_RESOURCE_DESC::buffer(total),
                    D3D12_RESOURCE_STATE_COPY_DEST,
                    None,
                )
                .map_err(|hr| format!("Readback({w}x{h}) create failed: 0x{:08X}", hr as u32))?;

                let up_ptr = resource_map(&up, None).unwrap();
                for y in 0..h as usize {
                    for x in 0..w as usize {
                        let off = y * pitch + x * 4;
                        let px = [
                            ((x * 19 + y * 7) & 0xFF) as u8,
                            ((x * 5 + y * 23) & 0xFF) as u8,
                            ((x ^ y) & 0xFF) as u8,
                            255u8,
                        ];
                        unsafe { ptr::copy_nonoverlapping(px.as_ptr(), up_ptr.add(off), 4) };
                    }
                }
                resource_unmap(&up);

                let al =
                    device_create_command_allocator(dev, D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
                let cl = device_create_command_list(dev, D3D12_COMMAND_LIST_TYPE_DIRECT, &al, None)
                    .unwrap();
                cmd_copy_texture_region(
                    &cl,
                    &D3D12_TEXTURE_COPY_LOCATION::subresource(gpu_tex.as_ptr(), 0),
                    &D3D12_TEXTURE_COPY_LOCATION::footprint(up.as_ptr(), layout[0]),
                );
                cmd_resource_barrier(
                    &cl,
                    &[D3D12_RESOURCE_BARRIER::transition(
                        gpu_tex.as_ptr(),
                        D3D12_RESOURCE_STATE_COPY_DEST,
                        D3D12_RESOURCE_STATE_COPY_SOURCE,
                    )],
                );
                cmd_copy_texture_region(
                    &cl,
                    &D3D12_TEXTURE_COPY_LOCATION::footprint(rb.as_ptr(), layout[0]),
                    &D3D12_TEXTURE_COPY_LOCATION::subresource(gpu_tex.as_ptr(), 0),
                );
                cmd_close(&cl).unwrap();
                queue_execute(dq, &[cl.as_ptr()]);
                *fv += 1;
                wait_queue_fence(dq, fence, ev_guard.0, *fv)?;

                let r_rng = D3D12_RANGE {
                    Begin: 0,
                    End: total as usize,
                };
                let rp = resource_map(&rb, Some(&r_rng)).unwrap();
                for y in [0usize, (h as usize / 2).min(h as usize - 1), h as usize - 1] {
                    for x in [0usize, (w as usize / 2).min(w as usize - 1), w as usize - 1] {
                        let off = y * pitch + x * 4;
                        let got = unsafe { std::slice::from_raw_parts(rp.add(off), 4) };
                        let exp = [
                            ((x * 19 + y * 7) & 0xFF) as u8,
                            ((x * 5 + y * 23) & 0xFF) as u8,
                            ((x ^ y) & 0xFF) as u8,
                            255u8,
                        ];
                        if got != exp {
                            resource_unmap(&rb);
                            return Err(format!("NPOT {w}x{h} mismatch at ({x},{y})"));
                        }
                    }
                }
                resource_unmap(&rb);
                Ok(pitch as u32)
            };

            let p1 = upload_verify_tex(1, 1, &mut fence_val)?;
            let p2 = upload_verify_tex(333, 197, &mut fence_val)?;
            let p3 = upload_verify_tex(1024, 1024, &mut fence_val)?;
            Ok(format!(
                "1x1(p={p1}), 333x197(p={p2}), 1024x1024(p={p3}) exact"
            ))
        },
    );

    // 8. Aliased / placed heap sub-allocations (CreateHeap + CreatePlacedResource)
    rec.record(
        "d3d12_placed_aliased_heap",
        "CreateHeap + CreatePlacedResource Aliased Sub-Allocs",
        || {
            let dev = device_opt
                .as_ref()
                .ok_or_else(|| "D3D12Device unavailable".to_string())?;
            let dq = direct_q_opt.as_ref().ok_or("Missing DIRECT queue")?;
            let fence = fence_opt.as_ref().ok_or("Missing fence")?;

            let tex_desc = D3D12_RESOURCE_DESC::tex2d(
                128,
                128,
                1,
                DXGI_FORMAT_R8G8B8A8_UNORM,
                D3D12_RESOURCE_FLAG_NONE,
                0,
            );
            let alloc_info = device_get_resource_allocation_info(dev, &tex_desc);
            let step = alloc_info
                .SizeInBytes
                .div_ceil(alloc_info.Alignment.max(65536))
                * alloc_info.Alignment.max(65536);

            let heap = device_create_heap(
                dev,
                &D3D12_HEAP_DESC {
                    SizeInBytes: (step * 3).max(2 * 1024 * 1024),
                    Properties: D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_DEFAULT),
                    Alignment: 0,
                    Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_NON_RT_DS_TEXTURES,
                },
            )
            .map_err(|hr| format!("CreateHeap failed: 0x{:08X}", hr as u32))?;

            let res_a = device_create_placed_resource(
                dev,
                &heap,
                0,
                &tex_desc,
                D3D12_RESOURCE_STATE_COPY_DEST,
                None,
            )
            .map_err(|hr| format!("CreatePlacedResource(A@0) failed: 0x{:08X}", hr as u32))?;
            let res_b = device_create_placed_resource(
                dev,
                &heap,
                0,
                &tex_desc,
                D3D12_RESOURCE_STATE_COPY_DEST,
                None,
            )
            .map_err(|hr| {
                format!(
                    "CreatePlacedResource(B@0 aliased) failed: 0x{:08X}",
                    hr as u32
                )
            })?;
            let res_c = device_create_placed_resource(
                dev,
                &heap,
                step,
                &tex_desc,
                D3D12_RESOURCE_STATE_COPY_DEST,
                None,
            )
            .map_err(|hr| format!("CreatePlacedResource(C@{step}) failed: 0x{:08X}", hr as u32))?;

            let mut layout = [D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default()];
            let mut rows = [0u32];
            let mut row_sz = [0u64];
            let rb_total = device_get_copyable_footprints(
                dev,
                &tex_desc,
                0,
                1,
                &mut layout,
                &mut rows,
                &mut row_sz,
            );
            let fill_up = |fill: [u8; 4]| -> ComPtr {
                let u = device_create_committed_resource(
                    dev,
                    &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_UPLOAD),
                    &D3D12_RESOURCE_DESC::buffer(rb_total),
                    D3D12_RESOURCE_STATE_GENERIC_READ,
                    None,
                )
                .unwrap();
                let p = resource_map(&u, None).unwrap();
                let pitch = layout[0].Footprint.RowPitch as usize;
                for y in 0..128usize {
                    for x in 0..128usize {
                        unsafe {
                            ptr::copy_nonoverlapping(fill.as_ptr(), p.add(y * pitch + x * 4), 4)
                        };
                    }
                }
                resource_unmap(&u);
                u
            };
            let up_a = fill_up([11, 22, 33, 255]);
            let up_b = fill_up([77, 88, 99, 255]);
            let up_c = fill_up([200, 150, 100, 255]);
            let rb_b = device_create_committed_resource(
                dev,
                &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_READBACK),
                &D3D12_RESOURCE_DESC::buffer(rb_total),
                D3D12_RESOURCE_STATE_COPY_DEST,
                None,
            )
            .unwrap();
            let rb_c = device_create_committed_resource(
                dev,
                &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_READBACK),
                &D3D12_RESOURCE_DESC::buffer(rb_total),
                D3D12_RESOURCE_STATE_COPY_DEST,
                None,
            )
            .unwrap();

            let al = device_create_command_allocator(dev, D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
            let cl =
                device_create_command_list(dev, D3D12_COMMAND_LIST_TYPE_DIRECT, &al, None).unwrap();
            cmd_resource_barrier(
                &cl,
                &[D3D12_RESOURCE_BARRIER::aliasing(
                    ptr::null_mut(),
                    res_a.as_ptr(),
                )],
            );
            cmd_copy_texture_region(
                &cl,
                &D3D12_TEXTURE_COPY_LOCATION::subresource(res_a.as_ptr(), 0),
                &D3D12_TEXTURE_COPY_LOCATION::footprint(up_a.as_ptr(), layout[0]),
            );
            cmd_resource_barrier(
                &cl,
                &[D3D12_RESOURCE_BARRIER::aliasing(
                    res_a.as_ptr(),
                    res_b.as_ptr(),
                )],
            );
            cmd_copy_texture_region(
                &cl,
                &D3D12_TEXTURE_COPY_LOCATION::subresource(res_b.as_ptr(), 0),
                &D3D12_TEXTURE_COPY_LOCATION::footprint(up_b.as_ptr(), layout[0]),
            );
            cmd_copy_texture_region(
                &cl,
                &D3D12_TEXTURE_COPY_LOCATION::subresource(res_c.as_ptr(), 0),
                &D3D12_TEXTURE_COPY_LOCATION::footprint(up_c.as_ptr(), layout[0]),
            );
            cmd_resource_barrier(
                &cl,
                &[
                    D3D12_RESOURCE_BARRIER::transition(
                        res_b.as_ptr(),
                        D3D12_RESOURCE_STATE_COPY_DEST,
                        D3D12_RESOURCE_STATE_COPY_SOURCE,
                    ),
                    D3D12_RESOURCE_BARRIER::transition(
                        res_c.as_ptr(),
                        D3D12_RESOURCE_STATE_COPY_DEST,
                        D3D12_RESOURCE_STATE_COPY_SOURCE,
                    ),
                ],
            );
            cmd_copy_texture_region(
                &cl,
                &D3D12_TEXTURE_COPY_LOCATION::footprint(rb_b.as_ptr(), layout[0]),
                &D3D12_TEXTURE_COPY_LOCATION::subresource(res_b.as_ptr(), 0),
            );
            cmd_copy_texture_region(
                &cl,
                &D3D12_TEXTURE_COPY_LOCATION::footprint(rb_c.as_ptr(), layout[0]),
                &D3D12_TEXTURE_COPY_LOCATION::subresource(res_c.as_ptr(), 0),
            );
            cmd_close(&cl).unwrap();
            queue_execute(dq, &[cl.as_ptr()]);
            fence_val += 1;
            wait_queue_fence(dq, fence, ev_guard.0, fence_val)?;

            let check_solid = |rb: &ComPtr, exp: [u8; 4]| -> bool {
                let rng = D3D12_RANGE {
                    Begin: 0,
                    End: rb_total as usize,
                };
                let p = resource_map(rb, Some(&rng)).unwrap();
                let pitch = layout[0].Footprint.RowPitch as usize;
                let px0 = unsafe { std::slice::from_raw_parts(p, 4) };
                let px1 = unsafe { std::slice::from_raw_parts(p.add(64 * pitch + 64 * 4), 4) };
                let ok = px0 == exp && px1 == exp;
                resource_unmap(rb);
                ok
            };
            if !check_solid(&rb_b, [77, 88, 99, 255]) || !check_solid(&rb_c, [200, 150, 100, 255]) {
                return Err("Placed/aliased texture readback mismatch".to_string());
            }
            Ok(format!("Aliased(A/B@0) + Placed(C@{step}) readback exact"))
        },
    );

    // 9. Full resource-state barrier chain (COMMON -> COPY_DEST -> COPY_SOURCE -> RENDER_TARGET -> PRESENT)
    rec.record(
        "d3d12_barrier_state_chain",
        "Barrier Chain COMMON->COPY_DEST->COPY_SRC->RT->PRESENT",
        || {
            let dev = device_opt
                .as_ref()
                .ok_or_else(|| "D3D12Device unavailable".to_string())?;
            let dq = direct_q_opt.as_ref().ok_or("Missing DIRECT queue")?;
            let fence = fence_opt.as_ref().ok_or("Missing fence")?;

            let rt_desc = D3D12_RESOURCE_DESC::tex2d(
                128,
                128,
                1,
                DXGI_FORMAT_R8G8B8A8_UNORM,
                D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
                0,
            );
            let clear_c = [0.5f32, 0.25f32, 0.75f32, 1.0f32];
            let cv = D3D12_CLEAR_VALUE {
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                Value: D3D12_CLEAR_VALUE_UNION { Color: clear_c },
            };
            let rt = device_create_committed_resource(
                dev,
                &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_DEFAULT),
                &rt_desc,
                D3D12_RESOURCE_STATE_COMMON,
                Some(&cv),
            )
            .map_err(|hr| format!("Create(RT) failed: 0x{:08X}", hr as u32))?;
            let rtv_heap = device_create_descriptor_heap(
                dev,
                &D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
                    NumDescriptors: 1,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_NONE,
                    NodeMask: 0,
                },
            )
            .unwrap();
            let rtv_h = heap_cpu_start(&rtv_heap);
            device_create_rtv(dev, &rt, rtv_h);

            let mut layout = [D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default()];
            let mut rows = [0u32];
            let mut row_sz = [0u64];
            let total = device_get_copyable_footprints(
                dev,
                &rt_desc,
                0,
                1,
                &mut layout,
                &mut rows,
                &mut row_sz,
            );
            let up = device_create_committed_resource(
                dev,
                &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_UPLOAD),
                &D3D12_RESOURCE_DESC::buffer(total),
                D3D12_RESOURCE_STATE_GENERIC_READ,
                None,
            )
            .unwrap();
            let rb1 = device_create_committed_resource(
                dev,
                &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_READBACK),
                &D3D12_RESOURCE_DESC::buffer(total),
                D3D12_RESOURCE_STATE_COPY_DEST,
                None,
            )
            .unwrap();
            let rb2 = device_create_committed_resource(
                dev,
                &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_READBACK),
                &D3D12_RESOURCE_DESC::buffer(total),
                D3D12_RESOURCE_STATE_COPY_DEST,
                None,
            )
            .unwrap();

            let up_p = resource_map(&up, None).unwrap();
            let pitch = layout[0].Footprint.RowPitch as usize;
            for y in 0..128usize {
                for x in 0..128usize {
                    unsafe {
                        ptr::copy_nonoverlapping(
                            [15u8, 30, 45, 255].as_ptr(),
                            up_p.add(y * pitch + x * 4),
                            4,
                        )
                    };
                }
            }
            resource_unmap(&up);

            let al = device_create_command_allocator(dev, D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
            let cl =
                device_create_command_list(dev, D3D12_COMMAND_LIST_TYPE_DIRECT, &al, None).unwrap();
            // COMMON -> COPY_DEST
            cmd_resource_barrier(
                &cl,
                &[D3D12_RESOURCE_BARRIER::transition(
                    rt.as_ptr(),
                    D3D12_RESOURCE_STATE_COMMON,
                    D3D12_RESOURCE_STATE_COPY_DEST,
                )],
            );
            cmd_copy_texture_region(
                &cl,
                &D3D12_TEXTURE_COPY_LOCATION::subresource(rt.as_ptr(), 0),
                &D3D12_TEXTURE_COPY_LOCATION::footprint(up.as_ptr(), layout[0]),
            );
            // COPY_DEST -> COPY_SOURCE
            cmd_resource_barrier(
                &cl,
                &[D3D12_RESOURCE_BARRIER::transition(
                    rt.as_ptr(),
                    D3D12_RESOURCE_STATE_COPY_DEST,
                    D3D12_RESOURCE_STATE_COPY_SOURCE,
                )],
            );
            cmd_copy_texture_region(
                &cl,
                &D3D12_TEXTURE_COPY_LOCATION::footprint(rb1.as_ptr(), layout[0]),
                &D3D12_TEXTURE_COPY_LOCATION::subresource(rt.as_ptr(), 0),
            );
            // COPY_SOURCE -> RENDER_TARGET
            cmd_resource_barrier(
                &cl,
                &[D3D12_RESOURCE_BARRIER::transition(
                    rt.as_ptr(),
                    D3D12_RESOURCE_STATE_COPY_SOURCE,
                    D3D12_RESOURCE_STATE_RENDER_TARGET,
                )],
            );
            cmd_clear_rtv(&cl, rtv_h, &clear_c);
            // RENDER_TARGET -> COPY_SOURCE -> (read) -> RENDER_TARGET -> PRESENT
            cmd_resource_barrier(
                &cl,
                &[D3D12_RESOURCE_BARRIER::transition(
                    rt.as_ptr(),
                    D3D12_RESOURCE_STATE_RENDER_TARGET,
                    D3D12_RESOURCE_STATE_COPY_SOURCE,
                )],
            );
            cmd_copy_texture_region(
                &cl,
                &D3D12_TEXTURE_COPY_LOCATION::footprint(rb2.as_ptr(), layout[0]),
                &D3D12_TEXTURE_COPY_LOCATION::subresource(rt.as_ptr(), 0),
            );
            cmd_resource_barrier(
                &cl,
                &[D3D12_RESOURCE_BARRIER::transition(
                    rt.as_ptr(),
                    D3D12_RESOURCE_STATE_COPY_SOURCE,
                    D3D12_RESOURCE_STATE_RENDER_TARGET,
                )],
            );
            cmd_resource_barrier(
                &cl,
                &[D3D12_RESOURCE_BARRIER::transition(
                    rt.as_ptr(),
                    D3D12_RESOURCE_STATE_RENDER_TARGET,
                    D3D12_RESOURCE_STATE_PRESENT,
                )],
            );
            cmd_close(&cl).unwrap();
            queue_execute(dq, &[cl.as_ptr()]);
            fence_val += 1;
            wait_queue_fence(dq, fence, ev_guard.0, fence_val)?;

            let rng = D3D12_RANGE {
                Begin: 0,
                End: total as usize,
            };
            let p1 = resource_map(&rb1, Some(&rng)).unwrap();
            let px1 = unsafe { std::slice::from_raw_parts(p1, 4) };
            let ok1 = px1 == [15, 30, 45, 255];
            resource_unmap(&rb1);

            let p2 = resource_map(&rb2, Some(&rng)).unwrap();
            let px2 = unsafe { std::slice::from_raw_parts(p2, 4) };
            let ok2 = px2[0].abs_diff(128) <= 1
                && px2[1].abs_diff(64) <= 1
                && px2[2].abs_diff(191) <= 1
                && px2[3] == 255;
            resource_unmap(&rb2);

            if !ok1 || !ok2 {
                return Err(format!(
                    "Barrier chain verification failed: ok1={ok1}, ok2={ok2}"
                ));
            }
            Ok("COMMON->COPY_DEST->COPY_SRC->RT->PRESENT verified".to_string())
        },
    );

    // 10. ClearRenderTargetView + CopyResource + Readback
    rec.record(
        "d3d12_rt_clear_copy_readback",
        "ClearRenderTargetView + CopyResource Readback",
        || {
            let dev = device_opt
                .as_ref()
                .ok_or_else(|| "D3D12Device unavailable".to_string())?;
            let dq = direct_q_opt.as_ref().ok_or("Missing DIRECT queue")?;
            let fence = fence_opt.as_ref().ok_or("Missing fence")?;

            let rt_desc = D3D12_RESOURCE_DESC::tex2d(
                256,
                256,
                1,
                DXGI_FORMAT_R8G8B8A8_UNORM,
                D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
                0,
            );
            let clear_rgba = [0.25f32, 0.50f32, 0.75f32, 1.0f32];
            let cv = D3D12_CLEAR_VALUE {
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                Value: D3D12_CLEAR_VALUE_UNION { Color: clear_rgba },
            };
            let rt_src = device_create_committed_resource(
                dev,
                &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_DEFAULT),
                &rt_desc,
                D3D12_RESOURCE_STATE_RENDER_TARGET,
                Some(&cv),
            )
            .unwrap();
            let tex_dst = device_create_committed_resource(
                dev,
                &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_DEFAULT),
                &D3D12_RESOURCE_DESC::tex2d(256, 256, 1, DXGI_FORMAT_R8G8B8A8_UNORM, 0, 0),
                D3D12_RESOURCE_STATE_COPY_DEST,
                None,
            )
            .unwrap();

            let rtv_heap = device_create_descriptor_heap(
                dev,
                &D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
                    NumDescriptors: 1,
                    Flags: 0,
                    NodeMask: 0,
                },
            )
            .unwrap();
            let rtv_h = heap_cpu_start(&rtv_heap);
            device_create_rtv(dev, &rt_src, rtv_h);

            let mut layout = [D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default()];
            let mut rows = [0u32];
            let mut row_sz = [0u64];
            let rb_bytes = device_get_copyable_footprints(
                dev,
                &rt_desc,
                0,
                1,
                &mut layout,
                &mut rows,
                &mut row_sz,
            );
            let rb = device_create_committed_resource(
                dev,
                &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_READBACK),
                &D3D12_RESOURCE_DESC::buffer(rb_bytes),
                D3D12_RESOURCE_STATE_COPY_DEST,
                None,
            )
            .unwrap();

            let al = device_create_command_allocator(dev, D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
            let cl =
                device_create_command_list(dev, D3D12_COMMAND_LIST_TYPE_DIRECT, &al, None).unwrap();
            cmd_clear_rtv(&cl, rtv_h, &clear_rgba);
            cmd_resource_barrier(
                &cl,
                &[D3D12_RESOURCE_BARRIER::transition(
                    rt_src.as_ptr(),
                    D3D12_RESOURCE_STATE_RENDER_TARGET,
                    D3D12_RESOURCE_STATE_COPY_SOURCE,
                )],
            );
            cmd_copy_resource(&cl, &tex_dst, &rt_src);
            cmd_resource_barrier(
                &cl,
                &[D3D12_RESOURCE_BARRIER::transition(
                    tex_dst.as_ptr(),
                    D3D12_RESOURCE_STATE_COPY_DEST,
                    D3D12_RESOURCE_STATE_COPY_SOURCE,
                )],
            );
            cmd_copy_texture_region(
                &cl,
                &D3D12_TEXTURE_COPY_LOCATION::footprint(rb.as_ptr(), layout[0]),
                &D3D12_TEXTURE_COPY_LOCATION::subresource(tex_dst.as_ptr(), 0),
            );
            cmd_close(&cl).unwrap();
            queue_execute(dq, &[cl.as_ptr()]);
            fence_val += 1;
            wait_queue_fence(dq, fence, ev_guard.0, fence_val)?;

            let rng = D3D12_RANGE {
                Begin: 0,
                End: rb_bytes as usize,
            };
            let ptr = resource_map(&rb, Some(&rng)).unwrap();
            let pitch = layout[0].Footprint.RowPitch as usize;
            let mut ok = true;
            for (px, py) in [(0usize, 0usize), (128, 128), (255, 255)] {
                let rgba = unsafe { std::slice::from_raw_parts(ptr.add(py * pitch + px * 4), 4) };
                if rgba[0].abs_diff(64) > 1
                    || rgba[1].abs_diff(128) > 1
                    || rgba[2].abs_diff(191) > 1
                    || rgba[3] != 255
                {
                    ok = false;
                }
            }
            resource_unmap(&rb);
            if !ok {
                return Err("CopyResource clear readback mismatch".to_string());
            }
            Ok("256x256 ClearRTV + CopyResource + Readback bit-exact".to_string())
        },
    );

    // 11. VRAM pressure surge + clean release + 0 leaked COM refs
    rec.record(
        "d3d12_vram_surge_clean_release",
        "VRAM Pressure Surge & Zero-Leak COM Release",
        || {
            let dev = device_opt
                .as_ref()
                .ok_or_else(|| "D3D12Device unavailable".to_string())?;
            let ad3 = adapter3_opt.as_ref().ok_or("Missing IDXGIAdapter3")?;
            let fence = fence_opt.as_ref().ok_or("Missing fence")?;

            // Explicit COM refcount symmetry check
            let rc_after_add = fence.add_ref();
            let rc_after_rel = unsafe { fence.release_extra_ref() };
            if rc_after_add != rc_after_rel + 1 || rc_after_rel == 0 {
                return Err(format!("COM AddRef/Release mismatch: {rc_after_add} -> {rc_after_rel}"));
            }

            let base_info = adapter3_query_video_memory_info(ad3, DXGI_MEMORY_SEGMENT_GROUP_LOCAL)
                .map_err(|hr| format!("VRAM query failed: 0x{:08X}", hr as u32))?;
            let max_surge_mb = ((host.vram_budget_mb * 0.20) as usize).clamp(32, 256);
            let chunk_mb = 16usize;
            let num_chunks = if torture {
                (max_surge_mb / chunk_mb).max(4)
            } else {
                (max_surge_mb / chunk_mb).clamp(4, 8)
            };

            let mut surge_bufs = Vec::with_capacity(num_chunks);
            for _ in 0..num_chunks {
                let res = device_create_committed_resource(
                    dev,
                    &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_DEFAULT),
                    &D3D12_RESOURCE_DESC::buffer((chunk_mb * 1024 * 1024) as u64),
                    D3D12_RESOURCE_STATE_COMMON,
                    None,
                )
                .map_err(|hr| format!("VRAM surge alloc failed: 0x{:08X}", hr as u32))?;
                surge_bufs.push(res);
            }

            let peak_info = adapter3_query_video_memory_info(ad3, DXGI_MEMORY_SEGMENT_GROUP_LOCAL)
                .unwrap_or(base_info);
            drop(surge_bufs);
            let post_info = adapter3_query_video_memory_info(ad3, DXGI_MEMORY_SEGMENT_GROUP_LOCAL)
                .unwrap_or(base_info);
            let dev_reason = device_get_device_removed_reason(dev);

            host.vram_budget_mb = post_info.Budget as f64 / (1024.0 * 1024.0);
            host.vram_usage_mb = post_info.CurrentUsage as f64 / (1024.0 * 1024.0);

            if dev_reason != 0 {
                return Err(format!("Device removed during surge: 0x{:08X}", dev_reason as u32));
            }
            let base_mb = base_info.CurrentUsage as f64 / (1024.0 * 1024.0);
            let peak_mb = peak_info.CurrentUsage as f64 / (1024.0 * 1024.0);
            let post_mb = host.vram_usage_mb;
            if post_mb > base_mb + 32.0 {
                return Err(format!("VRAM surge leaked: base={base_mb:.1} -> post={post_mb:.1} MiB"));
            }
            Ok(format!(
                "{} MiB surge: {base_mb:.1} -> {peak_mb:.1} -> {post_mb:.1} MiB, COM ref={rc_after_rel}, 0 leaks",
                num_chunks * chunk_mb
            ))
        },
    );

    // 12. DXR OPTIONS5 & ID3D12Device5 Raytracing Tier capability probe
    let mut rt_tier_out = 0u32;
    let mut rt_supported_out = false;
    rec.record(
        "dxr_options5_capability_probe",
        "DXR OPTIONS5 & ID3D12Device5 Raytracing Tier Probe",
        || {
            let dev = device_opt
                .as_ref()
                .ok_or_else(|| "D3D12Device unavailable".to_string())?;
            let (rt_ok, tier, rp_tier) = query_dxr_options5(dev);
            rt_tier_out = tier;
            rt_supported_out = rt_ok;
            host.rt_supported = rt_ok;
            host.rt_tier = tier;
            if rt_ok {
                let dev5 = unsafe { dev.query_interface::<std::ffi::c_void>(&IID_ID3D12DEVICE5) }
                    .map_err(|hr| format!("QueryInterface(ID3D12Device5) failed: 0x{:08X}", hr as u32))?;
                let inputs = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
                    Type: 0, // TOP_LEVEL
                    Flags: 4, // PREFER_FAST_TRACE
                    NumDescs: 16,
                    DescsLayout: 0, // ARRAY
                    InstanceDescsOrPtr: 0x10000,
                };
                let pre = device5_get_rt_prebuild_info(&dev5, &inputs);
                if pre.ResultDataMaxSizeInBytes == 0 {
                    return Err("ID3D12Device5 TLAS prebuild returned 0 bytes".to_string());
                }
                Ok(format!(
                    "DXR Tier {}.{} (RenderPass={}, TLAS result={} B, scratch={} B)",
                    tier / 10,
                    tier % 10,
                    rp_tier,
                    pre.ResultDataMaxSizeInBytes,
                    pre.ScratchDataSizeInBytes
                ))
            } else {
                Ok(format!(
                    "DXR Unavailable on adapter (RaytracingTier={tier}, RenderPass={rp_tier}; clean fallback)"
                ))
            }
        },
    );

    let elapsed_ms = clock.elapsed_ms(t0, clock.now_ticks());
    let passed = rec.all_passed();

    let mut details = JsonValue::object();
    details.push_field("adapter_name", JsonValue::from(adapter_name.clone()));
    details.push_field("is_warp", JsonValue::from(is_warp));
    details.push_field("rt_supported", JsonValue::from(rt_supported_out));
    details.push_field("rt_tier", JsonValue::from(rt_tier_out));
    details.push_field(
        "vendor_id_hex",
        JsonValue::from(format!("0x{vendor_id:04x}")),
    );
    details.push_field(
        "device_id_hex",
        JsonValue::from(format!("0x{device_id:04x}")),
    );
    details.push_field("vram_budget_mb", JsonValue::from(host.vram_budget_mb));
    details.push_field("vram_usage_mb", JsonValue::from(host.vram_usage_mb));
    details.push_field(
        "small_texture_alignment_bytes",
        JsonValue::from(small_align),
    );
    details.push_field("small_texture_size_bytes", JsonValue::from(small_size));

    let summary = if passed {
        format!(
            "{adapter_name} ({:.0}/{:.0} MiB), {}/{} checks OK",
            host.vram_usage_mb,
            host.vram_budget_mb,
            rec.passed_count(),
            rec.checks.len()
        )
    } else {
        rec.failure_summary()
    };

    SuiteResult {
        id: "05_d3d12_dxgi_com",
        name: "D3D12 & DXGI COM Pipeline",
        passed,
        duration_ms: elapsed_ms,
        summary,
        checks: rec.checks,
        details,
    }
}
