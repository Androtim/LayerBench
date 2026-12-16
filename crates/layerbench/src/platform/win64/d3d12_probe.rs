//! Suite 05: Live Win64 DXGI/D3D12 COM pipeline, VRAM budget probe, small-texture alignment, and GPU readback.

use super::dx12::*;
use super::ffi::{
    CloseHandle, CreateEventW, INFINITE, QpcClock, WAIT_OBJECT_0, WaitForSingleObject, from_wide_z,
};
use crate::json::JsonValue;
use crate::platform::{HostMetadata, SuiteResult};
use std::ptr;

pub fn run_suite(host: &mut HostMetadata) -> SuiteResult {
    let clock = QpcClock::new();
    let t0 = clock.now_ticks();
    let res = run_inner(host);
    let elapsed_ms = clock.elapsed_ms(t0, clock.now_ticks());

    match res {
        Ok((summary, details)) => SuiteResult {
            id: "05_d3d12_dxgi_com",
            name: "D3D12 & DXGI COM Pipeline",
            passed: true,
            duration_ms: elapsed_ms,
            summary,
            details,
        },
        Err(err) => {
            let mut details = JsonValue::object();
            details.push_field("error", JsonValue::from(err.clone()));
            SuiteResult {
                id: "05_d3d12_dxgi_com",
                name: "D3D12 & DXGI COM Pipeline",
                passed: false,
                duration_ms: elapsed_ms,
                summary: err,
                details,
            }
        }
    }
}

fn run_inner(host: &mut HostMetadata) -> Result<(String, JsonValue), String> {
    let procs = Dx12Procs::load()?;
    let factory = create_dxgi_factory4(&procs)
        .map_err(|hr| format!("CreateDXGIFactory2 failed: 0x{:08X}", hr as u32))?;

    let (adapter1, desc1, is_warp) = acquire_best_adapter(&factory)?;
    let adapter_name = from_wide_z(&desc1.Description);
    let adapter3 = unsafe { adapter1.query_interface::<std::ffi::c_void>(&IID_IDXGIADAPTER3) }
        .map_err(|hr| format!("QueryInterface(IDXGIAdapter3) failed: 0x{:08X}", hr as u32))?;
    let mem_info = adapter3_query_video_memory_info(&adapter3, DXGI_MEMORY_SEGMENT_GROUP_LOCAL)
        .map_err(|hr| format!("QueryVideoMemoryInfo failed: 0x{:08X}", hr as u32))?;

    host.gpu_adapter = adapter_name.clone();
    host.gpu_vendor_id = desc1.VendorId;
    host.gpu_device_id = desc1.DeviceId;
    host.vram_dedicated_mb = desc1.DedicatedVideoMemory as f64 / (1024.0 * 1024.0);
    host.vram_budget_mb = mem_info.Budget as f64 / (1024.0 * 1024.0);
    host.vram_usage_mb = mem_info.CurrentUsage as f64 / (1024.0 * 1024.0);

    let device = create_d3d12_device(&procs, &adapter1)
        .map_err(|hr| format!("D3D12CreateDevice failed: 0x{:08X}", hr as u32))?;

    let queue_desc = D3D12_COMMAND_QUEUE_DESC {
        Type: D3D12_COMMAND_LIST_TYPE_DIRECT,
        Priority: 0,
        Flags: 0,
        NodeMask: 0,
    };
    let queue = device_create_command_queue(&device, &queue_desc)
        .map_err(|hr| format!("CreateCommandQueue failed: 0x{:08X}", hr as u32))?;
    let allocator = device_create_command_allocator(&device, D3D12_COMMAND_LIST_TYPE_DIRECT)
        .map_err(|hr| format!("CreateCommandAllocator failed: 0x{:08X}", hr as u32))?;
    let cmd_list =
        device_create_command_list(&device, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None)
            .map_err(|hr| format!("CreateGraphicsCommandList failed: 0x{:08X}", hr as u32))?;

    let rtv_heap = device_create_descriptor_heap(
        &device,
        &D3D12_DESCRIPTOR_HEAP_DESC {
            Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
            NumDescriptors: 1,
            Flags: D3D12_DESCRIPTOR_HEAP_FLAG_NONE,
            NodeMask: 0,
        },
    )
    .map_err(|hr| format!("CreateDescriptorHeap(RTV) failed: 0x{:08X}", hr as u32))?;
    let rtv_handle = heap_cpu_start(&rtv_heap);

    // Small-texture alignment check (64x64 RGBA8 -> 16 KiB payload)
    let small_probe_desc = D3D12_RESOURCE_DESC::tex2d(
        64,
        64,
        1,
        DXGI_FORMAT_R8G8B8A8_UNORM,
        D3D12_RESOURCE_FLAG_NONE,
        D3D12_SMALL_RESOURCE_PLACEMENT_ALIGNMENT,
    );
    let alloc_info = device_get_resource_allocation_info(&device, &small_probe_desc);
    let small_tex_desc = D3D12_RESOURCE_DESC::tex2d(
        64,
        64,
        1,
        DXGI_FORMAT_R8G8B8A8_UNORM,
        D3D12_RESOURCE_FLAG_NONE,
        0,
    );
    let _small_tex = device_create_committed_resource(
        &device,
        &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_DEFAULT),
        &small_tex_desc,
        D3D12_RESOURCE_STATE_COMMON,
        None,
    )
    .map_err(|hr| {
        format!(
            "CreateCommittedResource(small_tex) failed: 0x{:08X}",
            hr as u32
        )
    })?;

    // 256x256 RenderTarget resource + RTV
    let rt_desc = D3D12_RESOURCE_DESC::tex2d(
        256,
        256,
        1,
        DXGI_FORMAT_R8G8B8A8_UNORM,
        D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
        0,
    );
    let clear_rgba = [0.25f32, 0.50f32, 0.75f32, 1.0f32];
    let clear_val = D3D12_CLEAR_VALUE {
        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
        Value: D3D12_CLEAR_VALUE_UNION { Color: clear_rgba },
    };
    let rt_res = device_create_committed_resource(
        &device,
        &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_DEFAULT),
        &rt_desc,
        D3D12_RESOURCE_STATE_COMMON,
        Some(&clear_val),
    )
    .map_err(|hr| format!("CreateCommittedResource(RT) failed: 0x{:08X}", hr as u32))?;
    device_create_rtv(&device, &rt_res, rtv_handle);

    let mut layouts = [D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default()];
    let mut rows = [0u32];
    let mut row_sizes = [0u64];
    let rt_rb_bytes = device_get_copyable_footprints(
        &device,
        &rt_desc,
        0,
        1,
        &mut layouts,
        &mut rows,
        &mut row_sizes,
    );
    let rt_readback = device_create_committed_resource(
        &device,
        &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_READBACK),
        &D3D12_RESOURCE_DESC::buffer(rt_rb_bytes),
        D3D12_RESOURCE_STATE_COPY_DEST,
        None,
    )
    .map_err(|hr| {
        format!(
            "CreateCommittedResource(RT readback) failed: 0x{:08X}",
            hr as u32
        )
    })?;

    // Upload -> Default -> Readback buffer copy verification (4096 bytes)
    const BUF_BYTES: usize = 4096;
    let buf_upload = device_create_committed_resource(
        &device,
        &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_UPLOAD),
        &D3D12_RESOURCE_DESC::buffer(BUF_BYTES as u64),
        D3D12_RESOURCE_STATE_GENERIC_READ,
        None,
    )
    .map_err(|hr| {
        format!(
            "CreateCommittedResource(upload) failed: 0x{:08X}",
            hr as u32
        )
    })?;
    let buf_default = device_create_committed_resource(
        &device,
        &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_DEFAULT),
        &D3D12_RESOURCE_DESC::buffer(BUF_BYTES as u64),
        D3D12_RESOURCE_STATE_COPY_DEST,
        None,
    )
    .map_err(|hr| {
        format!(
            "CreateCommittedResource(default buf) failed: 0x{:08X}",
            hr as u32
        )
    })?;
    let buf_readback = device_create_committed_resource(
        &device,
        &D3D12_HEAP_PROPERTIES::new(D3D12_HEAP_TYPE_READBACK),
        &D3D12_RESOURCE_DESC::buffer(BUF_BYTES as u64),
        D3D12_RESOURCE_STATE_COPY_DEST,
        None,
    )
    .map_err(|hr| {
        format!(
            "CreateCommittedResource(readback buf) failed: 0x{:08X}",
            hr as u32
        )
    })?;

    let mut pattern = [0u8; BUF_BYTES];
    for (i, b) in pattern.iter_mut().enumerate() {
        *b = ((i * 37 + 13) & 0xFF) as u8;
    }
    let up_ptr = resource_map(&buf_upload, None)
        .map_err(|hr| format!("Map(upload) failed: 0x{:08X}", hr as u32))?;
    unsafe {
        ptr::copy_nonoverlapping(pattern.as_ptr(), up_ptr, BUF_BYTES);
    }
    resource_unmap(&buf_upload);

    // Record commands
    cmd_resource_barrier(
        &cmd_list,
        &[D3D12_RESOURCE_BARRIER::transition(
            rt_res.as_ptr(),
            D3D12_RESOURCE_STATE_COMMON,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
        )],
    );
    cmd_clear_rtv(&cmd_list, rtv_handle, &clear_rgba);
    cmd_resource_barrier(
        &cmd_list,
        &[D3D12_RESOURCE_BARRIER::transition(
            rt_res.as_ptr(),
            D3D12_RESOURCE_STATE_RENDER_TARGET,
            D3D12_RESOURCE_STATE_COPY_SOURCE,
        )],
    );
    cmd_copy_texture_region(
        &cmd_list,
        &D3D12_TEXTURE_COPY_LOCATION::footprint(rt_readback.as_ptr(), layouts[0]),
        &D3D12_TEXTURE_COPY_LOCATION::subresource(rt_res.as_ptr(), 0),
    );
    cmd_copy_buffer_region(&cmd_list, &buf_default, 0, &buf_upload, 0, BUF_BYTES as u64);
    cmd_resource_barrier(
        &cmd_list,
        &[D3D12_RESOURCE_BARRIER::transition(
            buf_default.as_ptr(),
            D3D12_RESOURCE_STATE_COPY_DEST,
            D3D12_RESOURCE_STATE_COPY_SOURCE,
        )],
    );
    cmd_copy_buffer_region(
        &cmd_list,
        &buf_readback,
        0,
        &buf_default,
        0,
        BUF_BYTES as u64,
    );
    cmd_close(&cmd_list).map_err(|hr| format!("CommandList::Close failed: 0x{:08X}", hr as u32))?;

    let fence = device_create_fence(&device, 0)
        .map_err(|hr| format!("CreateFence failed: 0x{:08X}", hr as u32))?;
    let event = unsafe { CreateEventW(ptr::null_mut(), 0, 0, ptr::null()) };
    if event.is_null() {
        return Err("CreateEventW failed".to_string());
    }

    let lists = [cmd_list.as_ptr()];
    queue_execute(&queue, &lists);
    queue_signal(&queue, &fence, 1)
        .map_err(|hr| format!("CommandQueue::Signal failed: 0x{:08X}", hr as u32))?;
    unsafe { fence_set_event_on_completion(&fence, 1, event) }
        .map_err(|hr| format!("Fence::SetEventOnCompletion failed: 0x{:08X}", hr as u32))?;
    let wait_res = unsafe { WaitForSingleObject(event, INFINITE) };
    unsafe { CloseHandle(event) };
    if wait_res != WAIT_OBJECT_0 {
        return Err(format!("Fence wait failed: {wait_res}"));
    }

    // Verify cleared RT pixel readback
    let rb_range = D3D12_RANGE {
        Begin: 0,
        End: rt_rb_bytes as usize,
    };
    let rt_ptr = resource_map(&rt_readback, Some(&rb_range))
        .map_err(|hr| format!("Map(RT readback) failed: 0x{:08X}", hr as u32))?;
    let pitch = layouts[0].Footprint.RowPitch as usize;
    let mut pixel_ok = true;
    for (px, py) in [(0usize, 0usize), (128, 128), (255, 255)] {
        let off = py * pitch + px * 4;
        let rgba = unsafe { std::slice::from_raw_parts(rt_ptr.add(off), 4) };
        let ok = rgba[0].abs_diff(64) <= 1
            && rgba[1].abs_diff(128) <= 1
            && rgba[2].abs_diff(191) <= 1
            && rgba[3] == 255;
        if !ok {
            pixel_ok = false;
        }
    }
    resource_unmap(&rt_readback);
    if !pixel_ok {
        return Err("D3D12 ClearRenderTargetView readback pixel mismatch".to_string());
    }

    // Verify buffer copy readback
    let buf_range = D3D12_RANGE {
        Begin: 0,
        End: BUF_BYTES,
    };
    let buf_ptr = resource_map(&buf_readback, Some(&buf_range))
        .map_err(|hr| format!("Map(buffer readback) failed: 0x{:08X}", hr as u32))?;
    let got_bytes = unsafe { std::slice::from_raw_parts(buf_ptr, BUF_BYTES) };
    let buf_ok = got_bytes == pattern;
    resource_unmap(&buf_readback);
    if !buf_ok {
        return Err("D3D12 CopyBufferRegion readback byte mismatch".to_string());
    }

    let post_mem_info =
        adapter3_query_video_memory_info(&adapter3, DXGI_MEMORY_SEGMENT_GROUP_LOCAL)
            .unwrap_or(mem_info);
    host.vram_budget_mb = post_mem_info.Budget as f64 / (1024.0 * 1024.0);
    host.vram_usage_mb = post_mem_info.CurrentUsage as f64 / (1024.0 * 1024.0);

    let mut details = JsonValue::object();
    details.push_field("adapter_name", JsonValue::from(adapter_name.clone()));
    details.push_field("is_warp", JsonValue::from(is_warp));
    details.push_field(
        "vendor_id_hex",
        JsonValue::from(format!("0x{:04x}", desc1.VendorId)),
    );
    details.push_field(
        "device_id_hex",
        JsonValue::from(format!("0x{:04x}", desc1.DeviceId)),
    );
    details.push_field("vram_budget_mb", JsonValue::from(host.vram_budget_mb));
    details.push_field("vram_usage_mb", JsonValue::from(host.vram_usage_mb));
    details.push_field(
        "small_texture_alignment_bytes",
        JsonValue::from(alloc_info.Alignment),
    );
    details.push_field(
        "small_texture_size_bytes",
        JsonValue::from(alloc_info.SizeInBytes),
    );
    details.push_field("rt_clear_readback_ok", JsonValue::from(pixel_ok));
    details.push_field("buffer_copy_readback_ok", JsonValue::from(buf_ok));

    let summary = format!(
        "{adapter_name} (VRAM {:.0}/{:.0} MiB), align={}, readback OK",
        host.vram_usage_mb, host.vram_budget_mb, alloc_info.Alignment
    );
    Ok((summary, details))
}
