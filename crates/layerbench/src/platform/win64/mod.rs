//! Win64 platform suite runner and interactive launcher.

pub mod d3d12_heavy;
pub mod d3d12_probe;
pub mod d3d12_scene;
pub mod d3d12_traversal;
pub mod d3d12_v3;
pub mod dx12;
pub mod ffi;
pub mod pe_tls;
pub mod sync;
pub mod veh;
pub mod vfs;
pub mod wasapi;
pub mod window;

use self::dx12::{
    DXGI_MEMORY_SEGMENT_GROUP_LOCAL, Dx12Procs, IID_IDXGIADAPTER3, acquire_best_adapter,
    adapter3_query_video_memory_info, create_dxgi_factory4,
};
use self::ffi::{GetSystemInfo, SYSTEM_INFO, from_wide_z};
use crate::lab::{LabSettings, ResolutionMatrixEntry};
use crate::pak::{AssetPack, ensure_and_verify_pak};
use crate::platform::{
    GauntletOutput, HostMetadata, RunOptions, ScreenshotMeta, suite_matches_filter,
};
use std::path::Path;

pub fn run_all_suites(
    pak_path: &Path,
    screenshot_path: &Path,
    opts: &RunOptions,
) -> GauntletOutput {
    let mut host = HostMetadata::default();
    populate_basic_host_metadata(&mut host);
    let mut screenshot = ScreenshotMeta::default();
    let mut matrix: Vec<ResolutionMatrixEntry> = Vec::new();
    let mut suites = Vec::with_capacity(8);
    let filter = opts.suite_filter.as_deref();
    let torture = opts.torture;

    if suite_matches_filter("01_pe64_loader_tls", filter) {
        suites.push(pe_tls::run_suite(torture));
    }

    if suite_matches_filter("02_cpu_threads_sync", filter) {
        let (s2, cores, page_size) = sync::run_suite(torture);
        host.logical_cores = cores;
        host.page_size = page_size;
        suites.push(s2);
    }

    if suite_matches_filter("03_exceptions_veh_guard", filter) {
        suites.push(veh::run_suite(torture));
    }

    let mut pak_opt: Option<AssetPack> = None;
    if suite_matches_filter("04_vfs_async_streaming", filter) {
        let (s4, pak) = vfs::run_suite(pak_path, torture);
        pak_opt = pak;
        suites.push(s4);
    }

    if suite_matches_filter("05_d3d12_dxgi_com", filter) {
        suites.push(d3d12_probe::run_suite(&mut host, torture));
    } else if let Ok(procs) = Dx12Procs::load()
        && let Ok(factory) = create_dxgi_factory4(&procs)
        && let Ok((adapter1, desc1, _)) = acquire_best_adapter(&factory)
    {
        host.gpu_adapter = from_wide_z(&desc1.Description);
        host.gpu_vendor_id = desc1.VendorId;
        host.gpu_device_id = desc1.DeviceId;
        host.vram_dedicated_mb = desc1.DedicatedVideoMemory as f64 / (1024.0 * 1024.0);
        if let Ok(ad3) = unsafe { adapter1.query_interface::<std::ffi::c_void>(&IID_IDXGIADAPTER3) }
            && let Ok(info) =
                adapter3_query_video_memory_info(&ad3, DXGI_MEMORY_SEGMENT_GROUP_LOCAL)
        {
            host.vram_budget_mb = info.Budget as f64 / (1024.0 * 1024.0);
            host.vram_usage_mb = info.CurrentUsage as f64 / (1024.0 * 1024.0);
        }
    }

    let need_06 = suite_matches_filter("06_3d_scene_rendering_shaders", filter);
    let need_07 = suite_matches_filter("07_audio_spatial_48k", filter);
    if (need_06 || need_07) && pak_opt.is_none() {
        pak_opt = ensure_and_verify_pak(pak_path).ok();
    }

    if need_06 {
        suites.push(d3d12_scene::run_suite(
            pak_opt.as_ref(),
            screenshot_path,
            &mut screenshot,
            opts,
            &mut matrix,
        ));
    }

    if need_07 {
        suites.push(wasapi::run_suite(pak_opt.as_ref(), torture));
    }

    if suite_matches_filter("08_input_window_pacing", filter) {
        suites.push(window::run_suite(pak_path, torture));
    }

    if suite_matches_filter("09_heavy_adaptive_stress", filter) {
        if pak_opt.is_none() {
            pak_opt = ensure_and_verify_pak(pak_path).ok();
        }
        suites.push(d3d12_heavy::run_suite(pak_path, pak_opt.as_ref(), opts));
    }

    GauntletOutput {
        host,
        screenshot,
        matrix,
        suites,
    }
}

fn populate_basic_host_metadata(host: &mut HostMetadata) {
    let mut si = SYSTEM_INFO::default();
    unsafe {
        GetSystemInfo(&mut si);
    }
    host.logical_cores = si.dwNumberOfProcessors.max(1);
    host.page_size = si.dwPageSize.max(4096);
}

pub fn run_interactive(pak_path: &Path, settings: &LabSettings) -> Result<(), String> {
    window::run_interactive(pak_path, settings)
}

pub fn run_traversal(
    config: &crate::traversal::TraversalConfig,
    screenshot_path: Option<&Path>,
) -> crate::traversal::TraversalReport {
    d3d12_traversal::run_traversal_benchmark(config, screenshot_path)
}
