//! Fast-traversal streaming stutter benchmark model, procedural zone payloads,
//! fence-retired LRU pool tracking, and JSON/console reporting.

use crate::json::JsonValue;
use crate::lab::FrametimeStats;
use crate::math::Vec3;
use crate::pak::SceneVertex;
use crate::scene::CameraParams;
use std::collections::VecDeque;
use std::f32::consts::TAU;
use std::path::Path;

pub const DEFAULT_TRAVERSAL_ZONES: usize = 8;
pub const DEFAULT_TRAVERSAL_FRAMES_PER_PASS: usize = 120;
pub const DEFAULT_MAX_RESIDENT_ZONES: usize = 3;
pub const TRAVERSAL_SHADER_VARIANTS: usize = 4;

/// Configuration for `--traversal` / `--preset traversal`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraversalConfig {
    pub width: u32,
    pub height: u32,
    pub frames_per_pass: usize,
    pub zones: usize,
    pub headless: bool,
    pub save_screenshot: bool,
}

impl Default for TraversalConfig {
    fn default() -> Self {
        Self {
            width: 1280,
            height: 720,
            frames_per_pass: DEFAULT_TRAVERSAL_FRAMES_PER_PASS,
            zones: DEFAULT_TRAVERSAL_ZONES,
            headless: true,
            save_screenshot: false,
        }
    }
}

/// Deterministic descriptor for one procedural world zone along the fast-traversal route.
#[derive(Clone, Copy, Debug)]
pub struct TraversalZoneSpec {
    pub zone_id: usize,
    pub center: Vec3,
    pub shader_variant: usize,
    pub tex_dim: u32,
    pub tex_seed: u32,
    pub primary_color: [f32; 4],
    pub accent_color: [f32; 4],
    pub pillar_count: usize,
    pub rings: usize,
}

/// CPU-side dynamic geometry and mipmapped texture payload uploaded on zone stream-in.
#[derive(Clone, Debug)]
pub struct TraversalZoneCpuPayload {
    pub zone_id: usize,
    pub vertices: Vec<SceneVertex>,
    pub indices: Vec<u32>,
    pub tex_dim: u32,
    /// Mip levels from `tex_dim x tex_dim` down to `1 x 1` (RGBA8).
    pub tex_mips: Vec<Vec<u8>>,
    pub total_bytes: u64,
}

/// Per-pass metrics for either the cold (first) or warm (repeat) traversal pass.
#[derive(Clone, Debug, Default)]
pub struct TraversalPassReport {
    pub pass_name: String,
    pub stats: FrametimeStats,
    pub zones_visited: usize,
    pub streams_performed: u64,
    pub evictions_performed: u64,
    pub bytes_streamed: u64,
    pub pso_switches: u64,
    pub descriptor_updates: u64,
    pub avg_gpu_ms: f64,
    pub peak_vram_mb: f64,
}

/// Complete report emitted by fast-traversal streaming stutter mode.
#[derive(Clone, Debug, Default)]
pub struct TraversalReport {
    pub backend: String,
    pub adapter_name: String,
    pub width: u32,
    pub height: u32,
    pub frames_per_pass: usize,
    pub zones: usize,
    pub cold_pass: TraversalPassReport,
    pub warm_pass: TraversalPassReport,
    pub d3d12_errors: u32,
    pub resource_leaks: i64,
    pub device_removed_reason: i32,
    pub vram_before_mb: f64,
    pub vram_peak_mb: f64,
    pub vram_after_mb: f64,
    pub vram_budget_mb: f64,
    pub screenshot_path: String,
    pub screenshot_sha256: String,
    pub passed: bool,
    pub notes: String,
}

/// Tracks fence-retired zone resources so evicted GPU buffers/textures are only dropped
/// after the GPU has completed the fence value where they were last referenced.
#[derive(Debug)]
pub struct FenceRetiredPool<T> {
    max_resident: usize,
    resident: VecDeque<(usize, T)>,
    retired: VecDeque<(u64, T)>,
    pub streams_total: u64,
    pub evictions_total: u64,
    pub created_total: i64,
    pub released_total: i64,
}

impl<T> FenceRetiredPool<T> {
    pub fn new(max_resident: usize) -> Self {
        Self {
            max_resident: max_resident.max(1),
            resident: VecDeque::new(),
            retired: VecDeque::new(),
            streams_total: 0,
            evictions_total: 0,
            created_total: 0,
            released_total: 0,
        }
    }

    pub fn is_resident(&self, zone_id: usize) -> bool {
        self.resident.iter().any(|(id, _)| *id == zone_id)
    }

    pub fn resident_len(&self) -> usize {
        self.resident.len()
    }

    pub fn retired_len(&self) -> usize {
        self.retired.len()
    }

    pub fn get_mut(&mut self, zone_id: usize) -> Option<&mut T> {
        self.resident
            .iter_mut()
            .find(|(id, _)| *id == zone_id)
            .map(|(_, v)| v)
    }

    pub fn get(&self, zone_id: usize) -> Option<&T> {
        self.resident
            .iter()
            .find(|(id, _)| *id == zone_id)
            .map(|(_, v)| v)
    }

    /// Inserts a newly streamed zone resource and schedules oldest resident entries for
    /// fence-gated retirement whenever residency exceeds `max_resident`.
    pub fn insert_and_schedule_evict(&mut self, zone_id: usize, resource: T, retire_fence: u64) {
        self.created_total += 1;
        self.streams_total += 1;
        self.resident.push_back((zone_id, resource));
        while self.resident.len() > self.max_resident {
            if let Some((_, old)) = self.resident.pop_front() {
                self.retired.push_back((retire_fence, old));
            }
        }
    }

    /// Releases every retired resource whose fence has completed on the GPU.
    pub fn collect_completed(&mut self, completed_fence: u64) -> u64 {
        let mut freed = 0u64;
        while let Some((fence_val, _)) = self.retired.front() {
            if *fence_val <= completed_fence {
                let _ = self.retired.pop_front();
                self.released_total += 1;
                self.evictions_total += 1;
                freed += 1;
            } else {
                break;
            }
        }
        freed
    }

    /// Releases all resident and retired items after the caller has waited for the GPU to go idle.
    pub fn drain_all(&mut self) {
        while let Some((_, _)) = self.resident.pop_front() {
            self.released_total += 1;
        }
        while let Some((_, _)) = self.retired.pop_front() {
            self.released_total += 1;
            self.evictions_total += 1;
        }
    }

    pub fn leak_count(&self) -> i64 {
        self.created_total - self.released_total
    }
}

/// Builds a circular sequence of distinct procedural world zones spaced widely apart.
pub fn build_traversal_zones(count: usize) -> Vec<TraversalZoneSpec> {
    let n = count.max(2);
    let palettes: [([f32; 4], [f32; 4]); 4] = [
        ([0.78, 0.72, 0.62, 1.0], [0.92, 0.56, 0.24, 1.0]),
        ([0.52, 0.62, 0.74, 1.0], [0.22, 0.76, 0.94, 1.0]),
        ([0.46, 0.66, 0.52, 1.0], [0.94, 0.80, 0.28, 1.0]),
        ([0.66, 0.48, 0.58, 1.0], [0.94, 0.34, 0.48, 1.0]),
    ];

    let radius = 42.0f32;
    let mut out = Vec::with_capacity(n);
    for idx in 0..n {
        let angle = (idx as f32 / n as f32) * TAU;
        let shader_variant = idx % TRAVERSAL_SHADER_VARIANTS;
        let (primary_color, accent_color) = palettes[shader_variant];
        out.push(TraversalZoneSpec {
            zone_id: idx,
            center: Vec3::new(angle.cos() * radius, 0.0, angle.sin() * radius),
            shader_variant,
            tex_dim: 256,
            tex_seed: (idx as u32).wrapping_mul(0x9E37_79B9) ^ 0xA5A5_1357,
            primary_color,
            accent_color,
            pillar_count: 8 + (idx % 5) * 4,
            rings: 2 + (idx % 3),
        });
    }
    out
}

/// Computes `(active_zone_index, camera)` for a given frame along the rapid traversal route.
pub fn traversal_camera_for_frame(
    zones: &[TraversalZoneSpec],
    frame_idx: usize,
    total_frames: usize,
) -> (usize, CameraParams) {
    let n = zones.len().max(1);
    let frames = total_frames.max(1);
    let u = (frame_idx as f32) / (frames as f32);
    let zone_pos = u * (n as f32);
    let zone_idx = (zone_pos.floor() as usize).min(n - 1);
    let local_t = zone_pos - zone_idx as f32;
    let z = &zones[zone_idx];

    let sweep_yaw = (zone_idx as f32) * std::f32::consts::FRAC_PI_4 + local_t * 1.45;
    let pitch = 0.16 + 0.10 * (local_t * TAU).sin();
    let distance = 14.5 - 3.0 * (local_t * std::f32::consts::PI).sin();
    let target = Vec3::new(
        z.center.x + (local_t - 0.5) * 6.0,
        2.2 + 0.4 * (local_t * TAU).cos(),
        z.center.z + (local_t - 0.5) * 4.0,
    );
    (
        zone_idx,
        CameraParams {
            yaw: sweep_yaw,
            pitch,
            distance,
            target,
            anim_time: (frame_idx as f32) * 0.05,
        },
    )
}

/// Generates deterministic dynamic zone geometry (floor grid, colonnade pillars, orbiting rings,
/// central beacon) and a full RGBA8 mipmap chain for streaming upload.
pub fn synthesize_traversal_zone_payload(spec: &TraversalZoneSpec) -> TraversalZoneCpuPayload {
    let mut vertices: Vec<SceneVertex> = Vec::with_capacity(4096);
    let mut indices: Vec<u32> = Vec::with_capacity(12288);

    let c = spec.center;
    let base_mat = [
        match spec.shader_variant {
            1 => 0.90,
            2 => 0.20,
            _ => 0.08,
        },
        match spec.shader_variant {
            1 => 0.20,
            2 => 0.25,
            3 => 0.72,
            _ => 0.48,
        },
        spec.shader_variant as f32,
        0.0,
    ];
    let accent_mat = [0.85, 0.22, spec.shader_variant as f32, 1.0];

    // Subdivided floor slab for clear spatial traversal motion
    let grid = 12i32;
    let cell = 2.0f32;
    let half = (grid as f32 * cell) * 0.5;
    for gx in 0..grid {
        for gz in 0..grid {
            let x = c.x - half + (gx as f32 + 0.5) * cell;
            let z = c.z - half + (gz as f32 + 0.5) * cell;
            let checker = ((gx + gz) & 1) == 0;
            let col = if checker {
                spec.primary_color
            } else {
                [
                    spec.primary_color[0] * 0.78,
                    spec.primary_color[1] * 0.78,
                    spec.primary_color[2] * 0.80,
                    1.0,
                ]
            };
            push_box(
                &mut vertices,
                &mut indices,
                Vec3::new(x, -0.25, z),
                Vec3::new(cell * 0.96, 0.50, cell * 0.96),
                col,
                base_mat,
            );
        }
    }

    // Ring of tall pillars
    for p_idx in 0..spec.pillar_count {
        let ang = (p_idx as f32 / spec.pillar_count as f32) * TAU;
        let rad = 9.2f32;
        let h = 4.5 + ((p_idx + spec.zone_id) % 4) as f32 * 0.9;
        let px = c.x + ang.cos() * rad;
        let pz = c.z + ang.sin() * rad;
        push_box(
            &mut vertices,
            &mut indices,
            Vec3::new(px, h * 0.5, pz),
            Vec3::new(0.85, h, 0.85),
            spec.primary_color,
            base_mat,
        );
        push_box(
            &mut vertices,
            &mut indices,
            Vec3::new(px, h + 0.25, pz),
            Vec3::new(1.25, 0.5, 1.25),
            spec.accent_color,
            accent_mat,
        );
    }

    // Central stepped spire + surrounding faceted rings
    for s in 0..spec.rings {
        let y = 1.6 + s as f32 * 1.35;
        let r = 3.2 - s as f32 * 0.55;
        push_ring(
            &mut vertices,
            &mut indices,
            Vec3::new(c.x, y, c.z),
            r.max(1.2),
            0.22,
            24,
            spec.accent_color,
            accent_mat,
        );
    }
    push_box(
        &mut vertices,
        &mut indices,
        Vec3::new(c.x, 2.2, c.z),
        Vec3::new(1.6, 4.4, 1.6),
        spec.accent_color,
        accent_mat,
    );

    let tex_mips = synthesize_zone_texture_mips(spec.tex_dim, spec.tex_seed, spec.shader_variant);
    let vb_bytes = (vertices.len() * std::mem::size_of::<SceneVertex>()) as u64;
    let ib_bytes = (indices.len() * std::mem::size_of::<u32>()) as u64;
    let tex_bytes: u64 = tex_mips.iter().map(|m| m.len() as u64).sum();

    TraversalZoneCpuPayload {
        zone_id: spec.zone_id,
        vertices,
        indices,
        tex_dim: spec.tex_dim,
        tex_mips,
        total_bytes: vb_bytes + ib_bytes + tex_bytes,
    }
}

fn push_box(
    verts: &mut Vec<SceneVertex>,
    inds: &mut Vec<u32>,
    center: Vec3,
    size: Vec3,
    color: [f32; 4],
    material: [f32; 4],
) {
    let h = size * 0.5;
    let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
        (
            [0.0, 0.0, 1.0],
            [
                [-1.0, -1.0, 1.0],
                [1.0, -1.0, 1.0],
                [1.0, 1.0, 1.0],
                [-1.0, 1.0, 1.0],
            ],
        ),
        (
            [0.0, 0.0, -1.0],
            [
                [1.0, -1.0, -1.0],
                [-1.0, -1.0, -1.0],
                [-1.0, 1.0, -1.0],
                [1.0, 1.0, -1.0],
            ],
        ),
        (
            [1.0, 0.0, 0.0],
            [
                [1.0, -1.0, 1.0],
                [1.0, -1.0, -1.0],
                [1.0, 1.0, -1.0],
                [1.0, 1.0, 1.0],
            ],
        ),
        (
            [-1.0, 0.0, 0.0],
            [
                [-1.0, -1.0, -1.0],
                [-1.0, -1.0, 1.0],
                [-1.0, 1.0, 1.0],
                [-1.0, 1.0, -1.0],
            ],
        ),
        (
            [0.0, 1.0, 0.0],
            [
                [-1.0, 1.0, 1.0],
                [1.0, 1.0, 1.0],
                [1.0, 1.0, -1.0],
                [-1.0, 1.0, -1.0],
            ],
        ),
        (
            [0.0, -1.0, 0.0],
            [
                [-1.0, -1.0, -1.0],
                [1.0, -1.0, -1.0],
                [1.0, -1.0, 1.0],
                [-1.0, -1.0, 1.0],
            ],
        ),
    ];
    let uvs = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];

    for (n, corners) in faces {
        let base = verts.len() as u32;
        for (corner, uv) in corners.iter().zip(uvs.iter()) {
            verts.push(SceneVertex {
                pos: [
                    center.x + corner[0] * h.x,
                    center.y + corner[1] * h.y,
                    center.z + corner[2] * h.z,
                ],
                normal: n,
                uv: *uv,
                color,
                material,
            });
        }
        inds.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
}

#[allow(clippy::too_many_arguments)]
fn push_ring(
    verts: &mut Vec<SceneVertex>,
    inds: &mut Vec<u32>,
    center: Vec3,
    radius: f32,
    thickness: f32,
    segments: usize,
    color: [f32; 4],
    material: [f32; 4],
) {
    let segs = segments.max(8);
    let r_in = (radius - thickness).max(0.2);
    let r_out = radius + thickness;
    for i in 0..segs {
        let a0 = (i as f32 / segs as f32) * TAU;
        let a1 = ((i + 1) as f32 / segs as f32) * TAU;
        let mid_ang = (a0 + a1) * 0.5;
        let mx = center.x + mid_ang.cos() * ((r_in + r_out) * 0.5);
        let mz = center.z + mid_ang.sin() * ((r_in + r_out) * 0.5);
        let span = 2.0 * radius * (TAU / (segs as f32) * 0.5).sin().max(0.08);
        push_box(
            verts,
            inds,
            Vec3::new(mx, center.y, mz),
            Vec3::new(
                span.max(thickness * 1.4),
                thickness * 1.6,
                span.max(thickness * 1.4),
            ),
            color,
            material,
        );
    }
}

fn synthesize_zone_texture_mips(dim: u32, seed: u32, variant: usize) -> Vec<Vec<u8>> {
    let d = dim.clamp(16, 512) as usize;
    let mut base = vec![0u8; d * d * 4];
    for y in 0..d {
        let row_off = y * d * 4;
        for x in 0..d {
            let hx = (x as u32)
                .wrapping_mul(0x27D4_EB2D)
                .wrapping_add((y as u32).wrapping_mul(0x1656_67B1))
                ^ seed;
            let noise = ((hx ^ (hx >> 15)) & 0xFF) as f32 / 255.0;
            let grid = if (x % 32) < 2 || (y % 32) < 2 {
                0.72f32
            } else {
                1.0f32
            };
            let diag = (((x + y) % 64) as f32 / 64.0 - 0.5).abs() * 2.0;
            let (r, g, b) = match variant % 4 {
                0 => (0.80 + 0.14 * noise, 0.72 + 0.12 * diag, 0.62 + 0.10 * noise),
                1 => (0.48 + 0.25 * diag, 0.64 + 0.22 * noise, 0.80 + 0.16 * diag),
                2 => (0.42 + 0.18 * noise, 0.72 + 0.20 * diag, 0.54 + 0.18 * noise),
                _ => (0.76 + 0.18 * diag, 0.46 + 0.22 * noise, 0.60 + 0.20 * diag),
            };
            let idx = row_off + x * 4;
            base[idx] = ((r * grid).clamp(0.0, 1.0) * 255.0) as u8;
            base[idx + 1] = ((g * grid).clamp(0.0, 1.0) * 255.0) as u8;
            base[idx + 2] = ((b * grid).clamp(0.0, 1.0) * 255.0) as u8;
            base[idx + 3] = 255;
        }
    }

    let mut mips = vec![base];
    let mut mw = d;
    let mut mh = d;
    while mw > 1 || mh > 1 {
        let prev = mips.last().unwrap();
        let nw = (mw / 2).max(1);
        let nh = (mh / 2).max(1);
        let mut next = vec![0u8; nw * nh * 4];
        for y in 0..nh {
            for x in 0..nw {
                let sx = (x * 2).min(mw - 1);
                let sy = (y * 2).min(mh - 1);
                let sx1 = (sx + 1).min(mw - 1);
                let sy1 = (sy + 1).min(mh - 1);
                let i00 = (sy * mw + sx) * 4;
                let i10 = (sy * mw + sx1) * 4;
                let i01 = (sy1 * mw + sx) * 4;
                let i11 = (sy1 * mw + sx1) * 4;
                let dst = (y * nw + x) * 4;
                for ch in 0..4 {
                    let sum = prev[i00 + ch] as u32
                        + prev[i10 + ch] as u32
                        + prev[i01 + ch] as u32
                        + prev[i11 + ch] as u32;
                    next[dst + ch] = (sum / 4) as u8;
                }
            }
        }
        mips.push(next);
        mw = nw;
        mh = nh;
    }
    mips
}

impl TraversalPassReport {
    pub fn to_json(&self) -> JsonValue {
        let mut o = JsonValue::object();
        o.push_field("pass_name", JsonValue::from(self.pass_name.clone()));
        o.push_field("frame_count", JsonValue::from(self.stats.frame_count));
        o.push_field("avg_fps", JsonValue::from(self.stats.avg_fps));
        o.push_field("avg_frame_ms", JsonValue::from(self.stats.avg_frame_ms));
        o.push_field("min_frame_ms", JsonValue::from(self.stats.min_frame_ms));
        o.push_field("max_frame_ms", JsonValue::from(self.stats.max_frame_ms));
        o.push_field("low_1pct_fps", JsonValue::from(self.stats.low_1pct_fps));
        o.push_field(
            "one_percent_low_fps",
            JsonValue::from(self.stats.low_1pct_fps),
        );
        o.push_field("p99_ms", JsonValue::from(self.stats.p99_ms));
        o.push_field("low_0_1pct_fps", JsonValue::from(self.stats.low_0_1pct_fps));
        o.push_field(
            "point_one_percent_low_fps",
            JsonValue::from(self.stats.low_0_1pct_fps),
        );
        o.push_field("p999_ms", JsonValue::from(self.stats.p999_ms));
        o.push_field(
            "low_0_01pct_fps",
            JsonValue::from(self.stats.low_0_01pct_fps),
        );
        o.push_field("p9999_ms", JsonValue::from(self.stats.p9999_ms));
        o.push_field(
            "pct_over_16_67ms",
            JsonValue::from(self.stats.pct_over_16_67ms),
        );
        o.push_field(
            "pct_over_33_33ms",
            JsonValue::from(self.stats.pct_over_33_33ms),
        );
        o.push_field(
            "hitch_count_33ms",
            JsonValue::from(self.stats.hitch_count_33ms),
        );
        o.push_field("zones_visited", JsonValue::from(self.zones_visited));
        o.push_field("streams_performed", JsonValue::from(self.streams_performed));
        o.push_field(
            "evictions_performed",
            JsonValue::from(self.evictions_performed),
        );
        o.push_field("bytes_streamed", JsonValue::from(self.bytes_streamed));
        o.push_field("pso_switches", JsonValue::from(self.pso_switches));
        o.push_field(
            "descriptor_updates",
            JsonValue::from(self.descriptor_updates),
        );
        o.push_field("avg_gpu_ms", JsonValue::from(self.avg_gpu_ms));
        o.push_field("peak_vram_mb", JsonValue::from(self.peak_vram_mb));
        o
    }
}

impl TraversalReport {
    pub fn to_json(&self, version: &str, timestamp_utc: &str) -> JsonValue {
        let mut root = JsonValue::object();
        root.push_field("schema_version", JsonValue::from(4u32));
        root.push_field("layerbench_version", JsonValue::from(version));
        root.push_field("timestamp_utc", JsonValue::from(timestamp_utc));
        root.push_field("mode", JsonValue::from("traversal"));
        root.push_field("workload_preset", JsonValue::from("traversal"));
        root.push_field("overall_pass", JsonValue::from(self.passed));
        root.push_field("backend", JsonValue::from(self.backend.clone()));
        root.push_field("adapter_name", JsonValue::from(self.adapter_name.clone()));
        root.push_field("width", JsonValue::from(self.width));
        root.push_field("height", JsonValue::from(self.height));
        root.push_field("frames_per_pass", JsonValue::from(self.frames_per_pass));
        root.push_field("zones", JsonValue::from(self.zones));
        root.push_field("d3d12_errors", JsonValue::from(self.d3d12_errors));
        root.push_field("resource_leaks", JsonValue::from(self.resource_leaks));
        root.push_field(
            "device_removed_reason",
            JsonValue::from(self.device_removed_reason as i64),
        );
        root.push_field("vram_before_mb", JsonValue::from(self.vram_before_mb));
        root.push_field("vram_peak_mb", JsonValue::from(self.vram_peak_mb));
        root.push_field("vram_after_mb", JsonValue::from(self.vram_after_mb));
        root.push_field("vram_budget_mb", JsonValue::from(self.vram_budget_mb));
        root.push_field("notes", JsonValue::from(self.notes.clone()));
        if !self.screenshot_path.is_empty() {
            let mut shot = JsonValue::object();
            shot.push_field("path", JsonValue::from(self.screenshot_path.clone()));
            shot.push_field("width", JsonValue::from(self.width));
            shot.push_field("height", JsonValue::from(self.height));
            shot.push_field("sha256", JsonValue::from(self.screenshot_sha256.clone()));
            root.push_field("screenshot", shot);
        }

        let mut trav = JsonValue::object();
        trav.push_field("cold_pass", self.cold_pass.to_json());
        trav.push_field("warm_pass", self.warm_pass.to_json());
        root.push_field("traversal", trav);
        root
    }

    pub fn print_summary(&self, version: &str, out_json: &Path) {
        println!(
            "===================================================================================================="
        );
        println!(
            " LayerBench v{version} [TRAVERSAL] | {}x{} | {} frames/pass | {} zones | GPU: {}",
            self.width, self.height, self.frames_per_pass, self.zones, self.adapter_name
        );
        println!(
            "===================================================================================================="
        );
        println!(
            " {:<6} | {:>7} | {:>7} | {:>7} | {:>7} | {:>7} | {:>6} | {:>6} | {:>4} | {:>6} | {:>6} | {:>5}",
            "Pass",
            "Avg FPS",
            "1% Low",
            "0.1%Low",
            "0.01%L",
            "Max ms",
            ">16.7%",
            ">33.3%",
            "H33",
            "Stream",
            "Evict",
            "PSO"
        );
        println!(
            "--------+---------+---------+---------+---------+---------+--------+--------+------+--------+--------+------"
        );
        for p in [&self.cold_pass, &self.warm_pass] {
            println!(
                " {:<6} | {:>7.1} | {:>7.1} | {:>7.1} | {:>7.1} | {:>7.2} | {:>5.2}% | {:>5.2}% | {:>4} | {:>6} | {:>6} | {:>5}",
                p.pass_name,
                p.stats.avg_fps,
                p.stats.low_1pct_fps,
                p.stats.low_0_1pct_fps,
                p.stats.low_0_01pct_fps,
                p.stats.max_frame_ms,
                p.stats.pct_over_16_67ms,
                p.stats.pct_over_33_33ms,
                p.stats.hitch_count_33ms,
                p.streams_performed,
                p.evictions_performed,
                p.pso_switches
            );
        }
        println!(
            "----------------------------------------------------------------------------------------------------"
        );
        let status = if self.passed { "PASS" } else { "FAIL" };
        println!(
            " RESULT: {status} | D3D12 Errors: {} | Resource Leaks: {} | DeviceRemoved: 0x{:08X} | VRAM: {:.0}->{:.0}->{:.0}/{:.0} MiB",
            self.d3d12_errors,
            self.resource_leaks,
            self.device_removed_reason as u32,
            self.vram_before_mb,
            self.vram_peak_mb,
            self.vram_after_mb,
            self.vram_budget_mb
        );
        println!(" REPORT: {}", out_json.display());
        if !self.screenshot_path.is_empty() {
            println!(
                " FRAME : {} ({}x{}, SHA-256={})",
                self.screenshot_path, self.width, self.height, self.screenshot_sha256
            );
        }
        println!(
            "===================================================================================================="
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn traversal_zones_and_camera_cover_all_variants() {
        let zones = build_traversal_zones(8);
        assert_eq!(zones.len(), 8);
        let mut seen_variants = [false; TRAVERSAL_SHADER_VARIANTS];
        for (i, z) in zones.iter().enumerate() {
            assert_eq!(z.zone_id, i);
            seen_variants[z.shader_variant] = true;
        }
        assert!(seen_variants.iter().all(|&v| v));

        let (z0, cam0) = traversal_camera_for_frame(&zones, 0, 80);
        let (z_last, cam_last) = traversal_camera_for_frame(&zones, 79, 80);
        assert_eq!(z0, 0);
        assert_eq!(z_last, 7);
        assert!((cam0.target - cam_last.target).length() > 10.0);
    }

    #[test]
    fn traversal_payload_generates_valid_geometry_and_full_mip_chain() {
        let zones = build_traversal_zones(4);
        let payload = synthesize_traversal_zone_payload(&zones[1]);
        assert!(payload.vertices.len() > 100);
        assert!(payload.indices.len() > 100);
        assert!(payload.indices.len().is_multiple_of(3));
        assert!(payload.total_bytes > 0);
        // 256 -> 128 -> 64 -> 32 -> 16 -> 8 -> 4 -> 2 -> 1 = 9 mip levels
        assert_eq!(payload.tex_mips.len(), 9);
        assert_eq!(payload.tex_mips[0].len(), 256 * 256 * 4);
        assert_eq!(payload.tex_mips.last().unwrap().len(), 4);
    }

    #[test]
    fn fence_retired_pool_evicts_after_fence_and_reports_zero_leaks() {
        let mut pool = FenceRetiredPool::<u32>::new(3);
        for id in 0..8 {
            pool.insert_and_schedule_evict(id, id as u32, (id as u64) + 1);
            let _ = pool.collect_completed((id as u64).saturating_sub(1));
        }
        assert_eq!(pool.resident_len(), 3);
        assert_eq!(pool.streams_total, 8);
        assert!(pool.retired_len() > 0);
        pool.collect_completed(100);
        assert_eq!(pool.retired_len(), 0);
        assert_eq!(pool.evictions_total, 5);
        pool.drain_all();
        assert_eq!(pool.leak_count(), 0);
    }
}
