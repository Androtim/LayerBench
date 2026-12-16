//! Win64 platform suite runner and interactive launcher.

pub mod d3d12_probe;
pub mod d3d12_scene;
pub mod dx12;
pub mod ffi;
pub mod pe_tls;
pub mod sync;
pub mod veh;
pub mod vfs;
pub mod wasapi;
pub mod window;

use crate::platform::{GauntletOutput, HostMetadata, ScreenshotMeta};
use std::path::Path;

pub fn run_all_suites(pak_path: &Path, screenshot_path: &Path) -> GauntletOutput {
    let mut host = HostMetadata::default();
    let mut screenshot = ScreenshotMeta::default();
    let mut suites = Vec::with_capacity(8);

    suites.push(pe_tls::run_suite());

    let (s2, cores, page_size) = sync::run_suite();
    host.logical_cores = cores;
    host.page_size = page_size;
    suites.push(s2);

    suites.push(veh::run_suite());

    let (s4, pak_opt) = vfs::run_suite(pak_path);
    suites.push(s4);

    suites.push(d3d12_probe::run_suite(&mut host));
    suites.push(d3d12_scene::run_suite(
        pak_opt.as_ref(),
        screenshot_path,
        &mut screenshot,
    ));
    suites.push(wasapi::run_suite(pak_opt.as_ref()));
    suites.push(window::run_suite());

    GauntletOutput {
        host,
        screenshot,
        suites,
    }
}

pub fn run_interactive(pak_path: &Path) -> Result<(), String> {
    window::run_interactive(pak_path)
}
