//! Procedural heavyweight multi-tier citadel geometry, indirect batch builders,
//! and fast parallel 4K/2K/1K mipmapped PBR tile synthesis for LayerBench v0.4.0.

use crate::lab::WorkloadPreset;
use crate::math::{Mat4, Vec2, Vec3};
use crate::pak::{MeshSubRange, ProceduralMeshBundle, SceneVertex};
use crate::scene::InstanceData;
use std::sync::OnceLock;

/// Descriptor for one indirect `DrawIndexedInstanced` batch inside the heavy scene.
#[derive(Clone, Copy, Debug)]
pub struct IndirectBatchSpec {
    pub subrange_idx: usize,
    pub index_count: u32,
    pub start_index: u32,
    pub instance_count: u32,
    pub start_instance: u32,
    pub cast_shadow: bool,
}

#[derive(Clone, Copy)]
struct TriStyle {
    color: [f32; 4],
    material: [f32; 4],
}

struct MeshBuilder {
    verts: Vec<SceneVertex>,
    indices: Vec<u32>,
}

/// Generates the high-subdivision multi-tier procedural citadel / courtyard mesh bundle:
/// 0: Tiered Courtyard Plaza, Steps & Balustrades
/// 1: 32-Flute Colonnade Column + Torus Base + Stepped Capital
/// 2: Vaulted Stone Arch + Keystone
/// 3: Level-3 Subdivided Geodesic Crystal Core
/// 4: High-Subdivision Armillary Ring (72x14)
/// 5: Multi-Spire Crystalline Cluster (7 faceted prisms + base)
/// 6: Geodesic + Halo Satellite Cluster
/// 7: Atmospheric Particle Mote (8-tri octahedron)
pub fn generate_heavy_citadel_mesh() -> ProceduralMeshBundle {
    let mut mb = MeshBuilder {
        verts: Vec::with_capacity(20_000),
        indices: Vec::with_capacity(50_000),
    };
    let mut ranges = Vec::with_capacity(8);

    // 0: Tiered courtyard deck (12x12 subdivided stone grid + octagonal stepped dais + outer parapet)
    let g0_start = mb.indices.len() as u32;
    let grid = 10i32;
    let cell = 2.4f32;
    let half = (grid as f32 * cell) * 0.5;
    for gx in 0..grid {
        for gz in 0..grid {
            let cx = -half + (gx as f32 + 0.5) * cell;
            let cz = -half + (gz as f32 + 0.5) * cell;
            let checker = ((gx + gz) & 1) == 0;
            let tint = if checker {
                [0.86, 0.78, 0.67, 1.0]
            } else {
                [0.74, 0.58, 0.45, 1.0]
            };
            let tile_slot = (((gx * 3 + gz * 5) & 7) as f32) / 7.0;
            add_box(
                &mut mb,
                Vec3::new(cx, -0.20, cz),
                Vec3::new(cell * 0.992, 0.40, cell * 0.992),
                TriStyle {
                    color: tint,
                    material: [0.05, 0.50, 0.0, tile_slot],
                },
                Vec2::new(1.5, 1.5),
            );
        }
    }
    // Three-tier stepped central dais
    for (step, (rad, h, y)) in [(4.8f32, 0.22, 0.11), (3.5, 0.22, 0.33), (2.2, 0.22, 0.55)]
        .iter()
        .enumerate()
    {
        add_prism(
            &mut mb,
            Vec3::new(0.0, *y, 0.0),
            *rad,
            *h,
            24,
            TriStyle {
                color: [0.88 - step as f32 * 0.04, 0.78, 0.65, 1.0],
                material: [0.08, 0.42, 1.0, (step as f32) / 7.0],
            },
        );
    }
    // Bronze inlay ring on dais
    add_torus_ring(
        &mut mb,
        Vec3::new(0.0, 0.68, 0.0),
        1.55,
        0.07,
        48,
        10,
        TriStyle {
            color: [0.92, 0.72, 0.38, 1.0],
            material: [0.90, 0.22, 2.0, 0.28],
        },
    );
    ranges.push(MeshSubRange {
        kind_id: 0,
        index_start: g0_start,
        index_count: mb.indices.len() as u32 - g0_start,
    });

    // 1: High-subdivision fluted column (origin at base y=0, height=4.4)
    let g1_start = mb.indices.len() as u32;
    add_box(
        &mut mb,
        Vec3::new(0.0, 0.20, 0.0),
        Vec3::new(1.12, 0.40, 1.12),
        TriStyle {
            color: [0.84, 0.76, 0.65, 1.0],
            material: [0.05, 0.48, 1.0, 0.14],
        },
        Vec2::new(1.0, 1.0),
    );
    add_torus_ring(
        &mut mb,
        Vec3::new(0.0, 0.45, 0.0),
        0.46,
        0.09,
        32,
        10,
        TriStyle {
            color: [0.88, 0.70, 0.40, 1.0],
            material: [0.85, 0.25, 2.0, 0.28],
        },
    );
    add_fluted_shaft(
        &mut mb,
        Vec3::new(0.0, 2.15, 0.0),
        0.38,
        0.32,
        3.40,
        32,
        14,
        TriStyle {
            color: [0.90, 0.84, 0.74, 1.0],
            material: [0.05, 0.44, 1.0, 0.42],
        },
    );
    add_torus_ring(
        &mut mb,
        Vec3::new(0.0, 3.88, 0.0),
        0.40,
        0.08,
        32,
        10,
        TriStyle {
            color: [0.90, 0.68, 0.36, 1.0],
            material: [0.90, 0.22, 2.0, 0.56],
        },
    );
    add_box(
        &mut mb,
        Vec3::new(0.0, 4.12, 0.0),
        Vec3::new(1.06, 0.34, 1.06),
        TriStyle {
            color: [0.85, 0.76, 0.64, 1.0],
            material: [0.06, 0.46, 1.0, 0.70],
        },
        Vec2::new(1.0, 1.0),
    );
    ranges.push(MeshSubRange {
        kind_id: 1,
        index_start: g1_start,
        index_count: mb.indices.len() as u32 - g1_start,
    });

    // 2: High-subdivision vaulted stone arch (span 2.8m along X, rise 1.3m along Y)
    let g2_start = mb.indices.len() as u32;
    add_vaulted_arch(
        &mut mb,
        1.40,
        0.24,
        24,
        12,
        TriStyle {
            color: [0.87, 0.79, 0.68, 1.0],
            material: [0.06, 0.46, 1.0, 0.84],
        },
    );
    add_box(
        &mut mb,
        Vec3::new(0.0, 1.44, 0.0),
        Vec3::new(0.46, 0.52, 0.56),
        TriStyle {
            color: [0.92, 0.72, 0.38, 1.0],
            material: [0.88, 0.24, 2.0, 1.0],
        },
        Vec2::new(1.0, 1.0),
    );
    ranges.push(MeshSubRange {
        kind_id: 2,
        index_start: g2_start,
        index_count: mb.indices.len() as u32 - g2_start,
    });

    // 3: Level-3 geodesic crystal core (20 * 64 = 1,280 tris)
    let g3_start = mb.indices.len() as u32;
    add_subdivided_icosphere(&mut mb, Vec3::ZERO, 1.05, 3);
    ranges.push(MeshSubRange {
        kind_id: 3,
        index_start: g3_start,
        index_count: mb.indices.len() as u32 - g3_start,
    });

    // 4: High-subdivision armillary ring (72x14 = 2,016 tris)
    let g4_start = mb.indices.len() as u32;
    add_torus_ring(
        &mut mb,
        Vec3::ZERO,
        1.68,
        0.09,
        72,
        14,
        TriStyle {
            color: [0.92, 0.72, 0.38, 1.0],
            material: [0.92, 0.20, 2.0, 0.42],
        },
    );
    ranges.push(MeshSubRange {
        kind_id: 4,
        index_start: g4_start,
        index_count: mb.indices.len() as u32 - g4_start,
    });

    // 5: Multi-spire crystalline cluster (base + 7 angled quartz spires)
    let g5_start = mb.indices.len() as u32;
    add_prism(
        &mut mb,
        Vec3::new(0.0, 0.10, 0.0),
        0.52,
        0.20,
        8,
        TriStyle {
            color: [0.42, 0.48, 0.56, 1.0],
            material: [0.15, 0.38, 1.0, 0.14],
        },
    );
    for s in 0..7usize {
        let ang = (s as f32) * (std::f32::consts::TAU / 7.0);
        let rad = if s == 0 { 0.0 } else { 0.26 };
        let h = if s == 0 {
            1.15
        } else {
            0.65 + (s % 3) as f32 * 0.16
        };
        let tilt = if s == 0 { 0.0 } else { 0.24 };
        let col = match s % 3 {
            0 => [0.22, 0.74, 0.88, 1.0],
            1 => [0.94, 0.72, 0.36, 1.0],
            _ => [0.48, 0.86, 0.76, 1.0],
        };
        add_crystal_spire(
            &mut mb,
            Vec3::new(ang.cos() * rad, 0.16, ang.sin() * rad),
            0.14,
            h,
            6,
            ang,
            tilt,
            TriStyle {
                color: col,
                material: [0.80, 0.16, 3.0, (s as f32) / 7.0],
            },
        );
    }
    ranges.push(MeshSubRange {
        kind_id: 5,
        index_start: g5_start,
        index_count: mb.indices.len() as u32 - g5_start,
    });

    // 6: Geodesic + halo satellite cluster (~1,088 tris)
    let g6_start = mb.indices.len() as u32;
    add_subdivided_icosphere(&mut mb, Vec3::ZERO, 0.55, 2);
    add_torus_ring(
        &mut mb,
        Vec3::ZERO,
        0.92,
        0.07,
        40,
        10,
        TriStyle {
            color: [0.90, 0.70, 0.38, 1.0],
            material: [0.90, 0.20, 2.0, 0.70],
        },
    );
    ranges.push(MeshSubRange {
        kind_id: 6,
        index_start: g6_start,
        index_count: mb.indices.len() as u32 - g6_start,
    });

    // 7: Atmospheric particle mote (8 tris)
    let g7_start = mb.indices.len() as u32;
    add_octahedron(
        &mut mb,
        Vec3::ZERO,
        0.10,
        0.16,
        TriStyle {
            color: [1.0, 0.86, 0.56, 1.0],
            material: [0.85, 0.18, 3.0, 1.0],
        },
    );
    ranges.push(MeshSubRange {
        kind_id: 7,
        index_start: g7_start,
        index_count: mb.indices.len() as u32 - g7_start,
    });

    ProceduralMeshBundle {
        vertices: mb.verts,
        indices: mb.indices,
        ranges,
    }
}

/// Builds per-instance transform table and heterogeneous `ExecuteIndirect` batch descriptors
/// for `Heavy` (~1.9M tris/frame) or `Extreme` (~3.8M tris/frame) presets.
pub fn build_heavy_indirect_batches(
    mesh: &ProceduralMeshBundle,
    preset: WorkloadPreset,
    anim_time: f32,
) -> (Vec<InstanceData>, Vec<IndirectBatchSpec>, u64) {
    let mult = if preset == WorkloadPreset::Extreme {
        2usize
    } else {
        1usize
    };
    let mut instances = Vec::with_capacity(4096 * mult);
    let mut batches = Vec::with_capacity(64);
    let mut push_batch =
        |subrange_idx: usize, count: usize, cast_shadow: bool, inst_slice: &[InstanceData]| {
            let start_instance = instances.len() as u32;
            instances.extend_from_slice(inst_slice);
            let r = &mesh.ranges[subrange_idx];
            batches.push(IndirectBatchSpec {
                subrange_idx,
                index_count: r.index_count,
                start_index: r.index_start,
                instance_count: count as u32,
                start_instance,
                cast_shadow,
            });
        };

    // Batch 0: Courtyard plaza & stepped dais
    push_batch(
        0,
        1,
        true,
        &[InstanceData {
            model: Mat4::IDENTITY.to_flat_array(),
            tint: [1.0, 1.0, 1.0, 0.0],
        }],
    );

    // Batch 1: Concentric colonnade fluted columns (12 inner + 24 outer + extra in extreme)
    let mut cols = Vec::new();
    let inner_n = 12 * mult;
    let outer_n = 24 * mult;
    let inner_phase = 0.20f32;
    let outer_phase = 0.07f32;
    for i in 0..inner_n {
        let a = (i as f32) * std::f32::consts::TAU / (inner_n as f32) + inner_phase;
        let m = Mat4::translation(Vec3::new(a.cos() * 5.8, 0.0, a.sin() * 5.8))
            .mul_mat4(Mat4::rotation_y(-a));
        cols.push(InstanceData {
            model: m.to_flat_array(),
            tint: [0.98, 0.95, 0.90, ((i % 8) as f32) / 15.0],
        });
    }
    for i in 0..outer_n {
        let a = (i as f32) * std::f32::consts::TAU / (outer_n as f32) + outer_phase;
        let m = Mat4::translation(Vec3::new(a.cos() * 9.8, 0.0, a.sin() * 9.8))
            .mul_mat4(Mat4::rotation_y(-a))
            .mul_mat4(Mat4::scale(Vec3::new(1.12, 1.18, 1.12)));
        cols.push(InstanceData {
            model: m.to_flat_array(),
            tint: [0.95, 0.90, 0.84, ((i % 8) as f32) / 15.0],
        });
    }
    push_batch(1, cols.len(), true, &cols);

    // Batch 2: Vaulted stone arches spanning colonnade bays
    let mut arches = Vec::new();
    for i in 0..inner_n {
        let a0 = (i as f32) * std::f32::consts::TAU / (inner_n as f32) + inner_phase;
        let a1 = ((i + 1) as f32) * std::f32::consts::TAU / (inner_n as f32) + inner_phase;
        let am = (a0 + a1) * 0.5;
        let mid_r = 5.8 * ((a1 - a0) * 0.5).cos();
        let m = Mat4::translation(Vec3::new(am.cos() * mid_r, 4.22, am.sin() * mid_r))
            .mul_mat4(Mat4::rotation_y(-am + std::f32::consts::FRAC_PI_2))
            .mul_mat4(Mat4::scale(Vec3::new(1.0 / mult as f32, 0.95, 0.95)));
        arches.push(InstanceData {
            model: m.to_flat_array(),
            tint: [0.96, 0.92, 0.86, ((i % 8) as f32) / 15.0],
        });
    }
    for i in 0..outer_n {
        let a0 = (i as f32) * std::f32::consts::TAU / (outer_n as f32) + outer_phase;
        let a1 = ((i + 1) as f32) * std::f32::consts::TAU / (outer_n as f32) + outer_phase;
        let am = (a0 + a1) * 0.5;
        let mid_r = 9.8 * ((a1 - a0) * 0.5).cos();
        let m = Mat4::translation(Vec3::new(am.cos() * mid_r, 4.95, am.sin() * mid_r))
            .mul_mat4(Mat4::rotation_y(-am + std::f32::consts::FRAC_PI_2))
            .mul_mat4(Mat4::scale(Vec3::new(0.95 / mult as f32, 1.05, 1.05)));
        arches.push(InstanceData {
            model: m.to_flat_array(),
            tint: [0.94, 0.88, 0.80, ((i % 8) as f32) / 15.0],
        });
    }
    push_batch(2, arches.len(), true, &arches);

    // Batch 3: Central crystal core + 8 shrine geodesic cores
    let lift_y = 2.35 + (anim_time * 1.4).sin() * 0.10;
    let mut cores = vec![InstanceData {
        model: Mat4::translation(Vec3::new(0.0, lift_y, 0.0))
            .mul_mat4(Mat4::rotation_y(0.38 + anim_time * 0.45))
            .mul_mat4(Mat4::rotation_x(0.22))
            .to_flat_array(),
        tint: [1.0, 1.0, 1.0, 0.25],
    }];
    for k in 0..(8 * mult) {
        let a = (k as f32) * std::f32::consts::TAU / ((8 * mult) as f32);
        let m = Mat4::translation(Vec3::new(
            a.cos() * 7.8,
            1.65 + (anim_time + k as f32).sin() * 0.12,
            a.sin() * 7.8,
        ))
        .mul_mat4(Mat4::rotation_y(anim_time * 0.6 + a))
        .mul_mat4(Mat4::scale(Vec3::new(0.42, 0.42, 0.42)));
        cores.push(InstanceData {
            model: m.to_flat_array(),
            tint: [0.55, 0.90, 1.0, ((k % 8) as f32) / 15.0],
        });
    }
    push_batch(3, cores.len(), true, &cores);

    // Batch 4: Rotating armillary rings (3 central + shrine rings)
    let mut rings = vec![
        InstanceData {
            model: Mat4::translation(Vec3::new(0.0, lift_y, 0.0))
                .mul_mat4(Mat4::rotation_y(-0.25 - anim_time * 0.35))
                .mul_mat4(Mat4::rotation_x(0.42))
                .mul_mat4(Mat4::rotation_z(0.18))
                .to_flat_array(),
            tint: [1.0, 0.92, 0.72, 0.45],
        },
        InstanceData {
            model: Mat4::translation(Vec3::new(0.0, lift_y, 0.0))
                .mul_mat4(Mat4::rotation_y(0.65 + anim_time * 0.55))
                .mul_mat4(Mat4::rotation_x(-0.52))
                .mul_mat4(Mat4::rotation_z(-0.28))
                .mul_mat4(Mat4::scale(Vec3::new(0.84, 0.84, 0.84)))
                .to_flat_array(),
            tint: [0.46, 0.86, 1.0, 0.60],
        },
        InstanceData {
            model: Mat4::translation(Vec3::new(0.0, lift_y, 0.0))
                .mul_mat4(Mat4::rotation_x(1.12 + anim_time * 0.42))
                .mul_mat4(Mat4::rotation_z(anim_time * 0.33))
                .mul_mat4(Mat4::scale(Vec3::new(1.14, 1.14, 1.14)))
                .to_flat_array(),
            tint: [1.0, 0.78, 0.46, 0.75],
        },
    ];
    for k in 0..(8 * mult) {
        let a = (k as f32) * std::f32::consts::TAU / ((8 * mult) as f32);
        let m = Mat4::translation(Vec3::new(
            a.cos() * 7.8,
            1.65 + (anim_time + k as f32).sin() * 0.12,
            a.sin() * 7.8,
        ))
        .mul_mat4(Mat4::rotation_y(anim_time * 0.9 + a))
        .mul_mat4(Mat4::rotation_x(0.55))
        .mul_mat4(Mat4::scale(Vec3::new(0.46, 0.46, 0.46)));
        rings.push(InstanceData {
            model: m.to_flat_array(),
            tint: [0.96, 0.78, 0.44, ((k % 8) as f32) / 15.0],
        });
    }
    push_batch(4, rings.len(), true, &rings);

    // Batches 5..12 (8 indirect batches): Crystalline clusters around tiers & colonnades
    let total_crystals = 672 * mult;
    let crystal_batches = 8usize;
    let per_c_batch = total_crystals / crystal_batches;
    let palette = [
        [0.98, 0.84, 0.56, 0.0],
        [0.48, 0.88, 1.0, 0.13],
        [0.96, 0.60, 0.40, 0.27],
        [0.54, 0.94, 0.74, 0.40],
        [0.90, 0.74, 1.0, 0.53],
        [1.0, 0.92, 0.76, 0.67],
    ];
    for b in 0..crystal_batches {
        let mut chunk = Vec::with_capacity(per_c_batch);
        for j in 0..per_c_batch {
            let idx = b * per_c_batch + j;
            let ring = idx % 4;
            let a = (idx as f32) * 0.618_034 * std::f32::consts::TAU + anim_time * 0.04;
            let rad = 2.6 + (ring as f32) * 2.1 + ((idx % 7) as f32) * 0.22;
            let y = if ring == 0 {
                0.66
            } else if ring == 1 {
                0.0
            } else {
                0.0 + ((idx % 3) as f32) * 0.02
            };
            let sc = 0.26 + ((idx % 5) as f32) * 0.045;
            let m = Mat4::translation(Vec3::new(a.cos() * rad, y, a.sin() * rad))
                .mul_mat4(Mat4::rotation_y(a * 1.7))
                .mul_mat4(Mat4::scale(Vec3::new(sc, sc * 1.15, sc)));
            let mut tint = palette[idx % palette.len()];
            tint[3] = ((idx % 8) as f32) / 15.0;
            chunk.push(InstanceData {
                model: m.to_flat_array(),
                tint,
            });
        }
        push_batch(5, chunk.len(), true, &chunk);
    }

    // Batches 13..20 (8 indirect batches): Orbiting high-subdivision geodesic satellites
    let total_sats = 768 * mult;
    let sat_batches = 8usize;
    let per_s_batch = total_sats / sat_batches;
    for b in 0..sat_batches {
        let mut chunk = Vec::with_capacity(per_s_batch);
        for j in 0..per_s_batch {
            let idx = b * per_s_batch + j;
            let tier = idx / 24;
            let a = (idx as f32) * 0.381_966 * std::f32::consts::TAU
                + anim_time * (0.22 + (tier % 5) as f32 * 0.04);
            let rad = 6.2 + ((idx % 9) as f32) * 0.68 + (tier % 4) as f32 * 0.35;
            let y =
                2.0 + ((idx % 6) as f32) * 0.62 + (anim_time * 1.1 + idx as f32 * 0.3).sin() * 0.18;
            let sc = 0.22 + ((idx % 4) as f32) * 0.035;
            let m = Mat4::translation(Vec3::new(a.cos() * rad, y, a.sin() * rad))
                .mul_mat4(Mat4::rotation_y(a * 1.3))
                .mul_mat4(Mat4::rotation_x(anim_time * 0.7 + idx as f32 * 0.25))
                .mul_mat4(Mat4::scale(Vec3::new(sc, sc, sc)));
            let mut tint = palette[(idx + 2) % palette.len()];
            tint[3] = ((idx % 8) as f32) / 15.0;
            chunk.push(InstanceData {
                model: m.to_flat_array(),
                tint,
            });
        }
        push_batch(6, chunk.len(), true, &chunk);
    }

    // Batches 21..32 (12 indirect batches): Instanced atmospheric particle motes (no shadow pass)
    let total_parts = 2016 * mult;
    let part_batches = 12usize;
    let per_p_batch = total_parts / part_batches;
    for b in 0..part_batches {
        let mut chunk = Vec::with_capacity(per_p_batch);
        for j in 0..per_p_batch {
            let idx = b * per_p_batch + j;
            let a = (idx as f32) * 0.618_034 * std::f32::consts::TAU + anim_time * 0.14;
            let rad = 1.2 + ((idx * 17) % 100) as f32 * 0.10;
            let y =
                0.4 + ((idx * 31) % 70) as f32 * 0.09 + (anim_time * 1.4 + idx as f32).sin() * 0.25;
            let sc = 0.35 + ((idx % 3) as f32) * 0.15;
            let m = Mat4::translation(Vec3::new(a.cos() * rad, y, a.sin() * rad))
                .mul_mat4(Mat4::rotation_y(anim_time + idx as f32))
                .mul_mat4(Mat4::scale(Vec3::new(sc, sc, sc)));
            chunk.push(InstanceData {
                model: m.to_flat_array(),
                tint: [1.0, 0.88, 0.58, ((idx % 8) as f32) / 15.0],
            });
        }
        push_batch(7, chunk.len(), false, &chunk);
    }

    // Total shaded triangles per frame = shadow-casting pass + main geometry pass
    let main_tris: u64 = batches
        .iter()
        .map(|b| (b.index_count as u64 / 3) * (b.instance_count as u64))
        .sum();
    let shadow_tris: u64 = batches
        .iter()
        .filter(|b| b.cast_shadow)
        .map(|b| (b.index_count as u64 / 3) * (b.instance_count as u64))
        .sum();
    let total_tris_per_frame = main_tris + shadow_tris;

    (instances, batches, total_tris_per_frame)
}

/// Fast CPU-synthesized chunk of real mipmapped 4K/2K/1K PBR tiles + 16 MiB geometry/storage buffer.
pub struct StreamedChunkCpu {
    pub tex_specs: Vec<(u32, u32, Vec<Vec<u8>>)>,
    pub geom_u32_words: Vec<u32>,
    pub estimated_bytes: u64,
}

fn sin_lut() -> &'static [i32; 1024] {
    static LUT: OnceLock<[i32; 1024]> = OnceLock::new();
    LUT.get_or_init(|| {
        let mut arr = [0i32; 1024];
        for (i, slot) in arr.iter_mut().enumerate() {
            let ang = (i as f32) * std::f32::consts::TAU / 1024.0;
            *slot = (ang.sin() * 255.0).round() as i32;
        }
        arr
    })
}

#[derive(Clone, Copy)]
pub enum ProceduralTileKind {
    MarbleAlbedo,
    CheckerStoneAlbedo,
    TangentNormal,
    MicroRoughness,
}

/// Generates a full mip-chain RGBA8 procedural PBR texture rapidly using lookup-table turbulence
/// and parallel row synthesis for large 2K/4K textures.
pub fn generate_fast_mipmapped_tile(
    size: u32,
    seed: u32,
    kind: ProceduralTileKind,
) -> Vec<Vec<u8>> {
    let lut = sin_lut();
    let dim = size as usize;
    let mut mip0 = vec![0u8; dim * dim * 4];
    let shift = match size {
        4096 => 2usize,
        2048 => 1usize,
        _ => 0usize,
    };

    let fill_rows = |y_start: usize, slice: &mut [u8]| {
        let mut h = seed.wrapping_mul(0x9E37_79B9).wrapping_add(y_start as u32);
        for (dy, row) in slice.chunks_exact_mut(dim * 4).enumerate() {
            let y = y_start + dy;
            let y_scaled = (y >> shift) & 1023;
            let sy = lut[(y_scaled * 3 + (seed as usize & 255)) & 1023];
            for (x, px) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let x_scaled = (x >> shift) & 1023;
                h = h.wrapping_mul(1664525).wrapping_add(1013904223);
                let grain = ((h >> 24) as i32 & 15) - 8;
                match kind {
                    ProceduralTileKind::MarbleAlbedo => {
                        let turb = lut[(x_scaled * 4 + y_scaled * 2) & 1023] + (sy >> 1);
                        let vein_idx =
                            ((x_scaled * 5 + y_scaled * 3) as i32 + (turb >> 2)) as usize & 1023;
                        let vein = ((lut[vein_idx].abs()) * 210) >> 8;
                        let base = 188 + (vein >> 2) + (grain >> 1);
                        px[0] = (base + 18).clamp(40, 252) as u8;
                        px[1] = (base + 6).clamp(36, 245) as u8;
                        px[2] = (base - 14).clamp(28, 232) as u8;
                        px[3] = 255;
                    }
                    ProceduralTileKind::CheckerStoneAlbedo => {
                        let bx = ((x >> (7 + shift)) + (y >> (7 + shift))) & 1;
                        let edge = (x & ((128 << shift) - 1)) < (4 << shift)
                            || (y & ((128 << shift) - 1)) < (4 << shift);
                        let base = if edge {
                            118
                        } else if bx == 0 {
                            208
                        } else {
                            152
                        };
                        let wave = lut[(x_scaled * 3 + y_scaled) & 1023] >> 4;
                        px[0] = (base + wave + grain).clamp(24, 250) as u8;
                        px[1] = (base - 14 + wave + grain).clamp(20, 240) as u8;
                        px[2] = (base - 32 + (wave >> 1) + grain).clamp(16, 224) as u8;
                        px[3] = 255;
                    }
                    ProceduralTileKind::TangentNormal => {
                        let nx = (lut[(x_scaled * 6 + y_scaled) & 1023] >> 3) + (grain >> 1);
                        let ny = (lut[(y_scaled * 6 + x_scaled) & 1023] >> 3) + (grain >> 1);
                        px[0] = (128 + nx).clamp(64, 192) as u8;
                        px[1] = (128 + ny).clamp(64, 192) as u8;
                        px[2] = 248;
                        px[3] = 255;
                    }
                    ProceduralTileKind::MicroRoughness => {
                        let pat = lut[(x_scaled * 5 + y_scaled * 5) & 1023] >> 3;
                        let rough = (145 + pat + grain).clamp(40, 240) as u8;
                        px[0] = rough;
                        px[1] = (rough as i32 - 12).clamp(32, 230) as u8;
                        px[2] = (rough as i32 + 8).clamp(48, 248) as u8;
                        px[3] = 255;
                    }
                }
            }
        }
    };

    if dim >= 1024 {
        let threads = std::thread::available_parallelism()
            .map(|n| n.get().clamp(2, 8))
            .unwrap_or(4);
        let rows_per_t = (dim / threads).max(1);
        let chunk_bytes = rows_per_t * dim * 4;
        std::thread::scope(|s| {
            for (t_idx, part) in mip0.chunks_mut(chunk_bytes).enumerate() {
                let y0 = t_idx * rows_per_t;
                s.spawn(move || fill_rows(y0, part));
            }
        });
    } else {
        fill_rows(0, &mut mip0);
    }

    // Fast 2x2 box-filter mip chain down to 1x1
    let mut mips = Vec::with_capacity(13);
    mips.push(mip0);
    let mut w = dim;
    let mut h = dim;
    while w > 1 || h > 1 {
        let nw = (w / 2).max(1);
        let nh = (h / 2).max(1);
        let prev = mips.last().unwrap();
        let mut next = vec![0u8; nw * nh * 4];
        for y in 0..nh {
            let sy0 = (y * 2).min(h - 1);
            let sy1 = (sy0 + 1).min(h - 1);
            let r0 = sy0 * w * 4;
            let r1 = sy1 * w * 4;
            let dst_row = y * nw * 4;
            for x in 0..nw {
                let sx0 = (x * 2).min(w - 1) * 4;
                let sx1 = (x * 2 + 1).min(w - 1) * 4;
                let p00 = r0 + sx0;
                let p10 = r0 + sx1;
                let p01 = r1 + sx0;
                let p11 = r1 + sx1;
                let d = dst_row + x * 4;
                for c in 0..4 {
                    next[d + c] = ((prev[p00 + c] as u16
                        + prev[p10 + c] as u16
                        + prev[p01 + c] as u16
                        + prev[p11 + c] as u16)
                        >> 2) as u8;
                }
            }
        }
        mips.push(next);
        w = nw;
        h = nh;
    }
    mips
}

/// Synthesizes one ~64 MiB or ~128 MiB chunk containing real 4K/2K/1K mipmapped PBR tiles
/// plus a 16 MiB procedural geometry/storage buffer.
pub fn synthesize_streamed_vram_chunk(chunk_id: u32, chunk_mb: u32) -> StreamedChunkCpu {
    let albedo_dim = if chunk_mb >= 128 { 4096 } else { 2048 };
    let albedo_kind = if chunk_id.is_multiple_of(2) {
        ProceduralTileKind::MarbleAlbedo
    } else {
        ProceduralTileKind::CheckerStoneAlbedo
    };
    let albedo_mips =
        generate_fast_mipmapped_tile(albedo_dim, chunk_id.wrapping_mul(17) + 1, albedo_kind);
    let normal_mips = generate_fast_mipmapped_tile(
        2048,
        chunk_id.wrapping_mul(31) + 7,
        ProceduralTileKind::TangentNormal,
    );
    let rough_mips = generate_fast_mipmapped_tile(
        1024,
        chunk_id.wrapping_mul(53) + 13,
        ProceduralTileKind::MicroRoughness,
    );

    // 16 MiB geometry/storage buffer (4M u32 words)
    let geom_words = 4 * 1024 * 1024usize;
    let mut geom_u32_words = vec![0u32; geom_words];
    let mut seed = chunk_id.wrapping_mul(0x9E37_79B9) ^ 0xA55A_1234;
    for (i, w) in geom_u32_words.iter_mut().enumerate() {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        *w = seed ^ (i as u32);
    }

    let tex_bytes: u64 = [&albedo_mips, &normal_mips, &rough_mips]
        .iter()
        .flat_map(|m| m.iter())
        .map(|lvl| lvl.len() as u64)
        .sum();
    let buf_bytes = (geom_u32_words.len() * 4) as u64;

    StreamedChunkCpu {
        tex_specs: vec![
            (albedo_dim, albedo_dim, albedo_mips),
            (2048, 2048, normal_mips),
            (1024, 1024, rough_mips),
        ],
        geom_u32_words,
        estimated_bytes: tex_bytes + buf_bytes,
    }
}

fn push_tri(mb: &mut MeshBuilder, pts: [Vec3; 3], uvs: [Vec2; 3], style: TriStyle) {
    let n = (pts[1] - pts[0]).cross(pts[2] - pts[0]).normalized();
    let base = mb.verts.len() as u32;
    for i in 0..3 {
        mb.verts.push(SceneVertex {
            pos: pts[i].to_array(),
            normal: n.to_array(),
            uv: [uvs[i].x, uvs[i].y],
            color: style.color,
            material: style.material,
        });
    }
    mb.indices.extend_from_slice(&[base, base + 1, base + 2]);
}

fn push_quad(mb: &mut MeshBuilder, pts: [Vec3; 4], uv_scale: Vec2, style: TriStyle) {
    let u0 = Vec2::new(0.0, 0.0);
    let u1 = Vec2::new(uv_scale.x, 0.0);
    let u2 = Vec2::new(uv_scale.x, uv_scale.y);
    let u3 = Vec2::new(0.0, uv_scale.y);
    push_tri(mb, [pts[0], pts[1], pts[2]], [u0, u1, u2], style);
    push_tri(mb, [pts[0], pts[2], pts[3]], [u0, u2, u3], style);
}

fn add_box(mb: &mut MeshBuilder, center: Vec3, size: Vec3, style: TriStyle, uv_scale: Vec2) {
    let h = size * 0.5;
    let c = center;
    let p000 = Vec3::new(c.x - h.x, c.y - h.y, c.z - h.z);
    let p100 = Vec3::new(c.x + h.x, c.y - h.y, c.z - h.z);
    let p110 = Vec3::new(c.x + h.x, c.y + h.y, c.z - h.z);
    let p010 = Vec3::new(c.x - h.x, c.y + h.y, c.z - h.z);
    let p001 = Vec3::new(c.x - h.x, c.y - h.y, c.z + h.z);
    let p101 = Vec3::new(c.x + h.x, c.y - h.y, c.z + h.z);
    let p111 = Vec3::new(c.x + h.x, c.y + h.y, c.z + h.z);
    let p011 = Vec3::new(c.x - h.x, c.y + h.y, c.z + h.z);

    push_quad(mb, [p000, p010, p110, p100], uv_scale, style);
    push_quad(mb, [p101, p111, p011, p001], uv_scale, style);
    push_quad(mb, [p010, p011, p111, p110], uv_scale, style);
    push_quad(mb, [p001, p000, p100, p101], uv_scale, style);
    push_quad(mb, [p100, p110, p111, p101], uv_scale, style);
    push_quad(mb, [p001, p011, p010, p000], uv_scale, style);
}

fn add_prism(
    mb: &mut MeshBuilder,
    center: Vec3,
    radius: f32,
    height: f32,
    sides: usize,
    style: TriStyle,
) {
    let hy = height * 0.5;
    let top_c = Vec3::new(center.x, center.y + hy, center.z);
    let bot_c = Vec3::new(center.x, center.y - hy, center.z);
    for i in 0..sides {
        let a0 = (i as f32) / (sides as f32) * std::f32::consts::TAU;
        let a1 = ((i + 1) as f32) / (sides as f32) * std::f32::consts::TAU;
        let b0 = Vec3::new(
            center.x + a0.cos() * radius,
            center.y - hy,
            center.z + a0.sin() * radius,
        );
        let b1 = Vec3::new(
            center.x + a1.cos() * radius,
            center.y - hy,
            center.z + a1.sin() * radius,
        );
        let t0 = Vec3::new(
            center.x + a0.cos() * radius,
            center.y + hy,
            center.z + a0.sin() * radius,
        );
        let t1 = Vec3::new(
            center.x + a1.cos() * radius,
            center.y + hy,
            center.z + a1.sin() * radius,
        );
        push_quad(mb, [b0, t0, t1, b1], Vec2::new(1.0, 1.0), style);
        push_tri(
            mb,
            [top_c, t1, t0],
            [
                Vec2::new(0.5, 0.5),
                Vec2::new(1.0, 0.0),
                Vec2::new(0.0, 0.0),
            ],
            style,
        );
        push_tri(
            mb,
            [bot_c, b0, b1],
            [
                Vec2::new(0.5, 0.5),
                Vec2::new(0.0, 0.0),
                Vec2::new(1.0, 0.0),
            ],
            style,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn add_fluted_shaft(
    mb: &mut MeshBuilder,
    center: Vec3,
    r_bot: f32,
    r_top: f32,
    height: f32,
    radial_segs: usize,
    height_segs: usize,
    style: TriStyle,
) {
    let hy = height * 0.5;
    let pt = |ri: usize, hi: usize| -> Vec3 {
        let u = (ri as f32) / (radial_segs as f32) * std::f32::consts::TAU;
        let v = (hi as f32) / (height_segs as f32);
        let flute = 1.0 + 0.07 * (u * 12.0).cos();
        let r = (r_bot + (r_top - r_bot) * v) * flute;
        Vec3::new(
            center.x + u.cos() * r,
            center.y - hy + v * height,
            center.z + u.sin() * r,
        )
    };
    for hi in 0..height_segs {
        for ri in 0..radial_segs {
            let p00 = pt(ri, hi);
            let p10 = pt(ri + 1, hi);
            let p11 = pt(ri + 1, hi + 1);
            let p01 = pt(ri, hi + 1);
            push_quad(mb, [p00, p01, p11, p10], Vec2::new(1.0, 1.0), style);
        }
    }
}

fn add_torus_ring(
    mb: &mut MeshBuilder,
    center: Vec3,
    major_r: f32,
    minor_r: f32,
    major_seg: usize,
    minor_seg: usize,
    style: TriStyle,
) {
    let ring_pt = |i: usize, j: usize| -> Vec3 {
        let u = (i as f32) / (major_seg as f32) * std::f32::consts::TAU;
        let v = (j as f32) / (minor_seg as f32) * std::f32::consts::TAU;
        let r = major_r + minor_r * v.cos();
        Vec3::new(
            center.x + u.cos() * r,
            center.y + minor_r * v.sin(),
            center.z + u.sin() * r,
        )
    };
    for i in 0..major_seg {
        for j in 0..minor_seg {
            let p00 = ring_pt(i, j);
            let p10 = ring_pt(i + 1, j);
            let p11 = ring_pt(i + 1, j + 1);
            let p01 = ring_pt(i, j + 1);
            push_quad(mb, [p00, p01, p11, p10], Vec2::new(1.0, 1.0), style);
        }
    }
}

fn add_vaulted_arch(
    mb: &mut MeshBuilder,
    span_radius: f32,
    tube_radius: f32,
    arch_segs: usize,
    prof_segs: usize,
    style: TriStyle,
) {
    let arch_pt = |i: usize, j: usize| -> Vec3 {
        let theta = (i as f32) / (arch_segs as f32) * std::f32::consts::PI;
        let phi = (j as f32) / (prof_segs as f32) * std::f32::consts::TAU;
        let radial_off = tube_radius * phi.cos();
        let r = span_radius + radial_off;
        Vec3::new(r * theta.cos(), r * theta.sin(), tube_radius * phi.sin())
    };
    for i in 0..arch_segs {
        for j in 0..prof_segs {
            let p00 = arch_pt(i, j);
            let p10 = arch_pt(i + 1, j);
            let p11 = arch_pt(i + 1, j + 1);
            let p01 = arch_pt(i, j + 1);
            push_quad(mb, [p00, p01, p11, p10], Vec2::new(1.0, 1.0), style);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn add_crystal_spire(
    mb: &mut MeshBuilder,
    base: Vec3,
    radius: f32,
    height: f32,
    sides: usize,
    yaw: f32,
    tilt: f32,
    style: TriStyle,
) {
    let rot = Mat4::rotation_y(yaw).mul_mat4(Mat4::rotation_x(tilt));
    let xform = |p: Vec3| base + rot.transform_point(p);
    let tip = xform(Vec3::new(0.0, height, 0.0));
    let sh_h = height * 0.72;
    let bot_c = xform(Vec3::ZERO);
    for i in 0..sides {
        let a0 = (i as f32) / (sides as f32) * std::f32::consts::TAU;
        let a1 = ((i + 1) as f32) / (sides as f32) * std::f32::consts::TAU;
        let b0 = xform(Vec3::new(a0.cos() * radius, 0.0, a0.sin() * radius));
        let b1 = xform(Vec3::new(a1.cos() * radius, 0.0, a1.sin() * radius));
        let t0 = xform(Vec3::new(
            a0.cos() * radius * 0.78,
            sh_h,
            a0.sin() * radius * 0.78,
        ));
        let t1 = xform(Vec3::new(
            a1.cos() * radius * 0.78,
            sh_h,
            a1.sin() * radius * 0.78,
        ));
        push_quad(mb, [b0, t0, t1, b1], Vec2::new(1.0, 1.0), style);
        push_tri(
            mb,
            [tip, t1, t0],
            [
                Vec2::new(0.5, 1.0),
                Vec2::new(1.0, 0.0),
                Vec2::new(0.0, 0.0),
            ],
            style,
        );
        push_tri(
            mb,
            [bot_c, b0, b1],
            [
                Vec2::new(0.5, 0.5),
                Vec2::new(0.0, 0.0),
                Vec2::new(1.0, 0.0),
            ],
            style,
        );
    }
}

fn add_octahedron(mb: &mut MeshBuilder, center: Vec3, radius: f32, half_h: f32, style: TriStyle) {
    let top = center + Vec3::new(0.0, half_h, 0.0);
    let bot = center - Vec3::new(0.0, half_h, 0.0);
    let ring = [
        center + Vec3::new(radius, 0.0, 0.0),
        center + Vec3::new(0.0, 0.0, radius),
        center + Vec3::new(-radius, 0.0, 0.0),
        center + Vec3::new(0.0, 0.0, -radius),
    ];
    for i in 0..4 {
        let a = ring[i];
        let b = ring[(i + 1) % 4];
        push_tri(
            mb,
            [top, b, a],
            [
                Vec2::new(0.5, 1.0),
                Vec2::new(1.0, 0.0),
                Vec2::new(0.0, 0.0),
            ],
            style,
        );
        push_tri(
            mb,
            [bot, a, b],
            [
                Vec2::new(0.5, 0.0),
                Vec2::new(0.0, 1.0),
                Vec2::new(1.0, 1.0),
            ],
            style,
        );
    }
}

fn add_subdivided_icosphere(mb: &mut MeshBuilder, center: Vec3, radius: f32, level: u32) {
    let phi = (1.0 + 5.0f32.sqrt()) * 0.5;
    let raw = [
        Vec3::new(-1.0, phi, 0.0),
        Vec3::new(1.0, phi, 0.0),
        Vec3::new(-1.0, -phi, 0.0),
        Vec3::new(1.0, -phi, 0.0),
        Vec3::new(0.0, -1.0, phi),
        Vec3::new(0.0, 1.0, phi),
        Vec3::new(0.0, -1.0, -phi),
        Vec3::new(0.0, 1.0, -phi),
        Vec3::new(phi, 0.0, -1.0),
        Vec3::new(phi, 0.0, 1.0),
        Vec3::new(-phi, 0.0, -1.0),
        Vec3::new(-phi, 0.0, 1.0),
    ];
    let v: Vec<Vec3> = raw.iter().map(|p| p.normalized()).collect();
    let base_faces: [[usize; 3]; 20] = [
        [0, 11, 5],
        [0, 5, 1],
        [0, 1, 7],
        [0, 7, 10],
        [0, 10, 11],
        [1, 5, 9],
        [5, 11, 4],
        [11, 10, 2],
        [10, 7, 6],
        [7, 1, 8],
        [3, 9, 4],
        [3, 4, 2],
        [3, 2, 6],
        [3, 6, 8],
        [3, 8, 9],
        [4, 9, 5],
        [2, 4, 11],
        [6, 2, 10],
        [8, 6, 7],
        [9, 8, 1],
    ];
    let mut tris: Vec<[Vec3; 3]> = base_faces
        .iter()
        .map(|f| [v[f[0]], v[f[1]], v[f[2]]])
        .collect();
    for _ in 0..level {
        let mut next = Vec::with_capacity(tris.len() * 4);
        for [a, b, c] in tris {
            let m01 = ((a + b) * 0.5).normalized();
            let m12 = ((b + c) * 0.5).normalized();
            let m20 = ((c + a) * 0.5).normalized();
            next.push([a, m01, m20]);
            next.push([m01, b, m12]);
            next.push([m20, m12, c]);
            next.push([m01, m12, m20]);
        }
        tris = next;
    }

    let palette = [
        TriStyle {
            color: [0.94, 0.72, 0.34, 1.0],
            material: [0.92, 0.18, 2.0, 0.15],
        },
        TriStyle {
            color: [0.92, 0.37, 0.24, 1.0],
            material: [0.10, 0.26, 3.0, 0.42],
        },
        TriStyle {
            color: [0.15, 0.60, 0.72, 1.0],
            material: [0.78, 0.22, 3.0, 0.68],
        },
        TriStyle {
            color: [0.95, 0.86, 0.70, 1.0],
            material: [0.85, 0.24, 2.0, 0.90],
        },
    ];
    for (idx, [a, b, c]) in tris.into_iter().enumerate() {
        let pa = center + a * radius;
        let mut pb = center + b * radius;
        let mut pc = center + c * radius;
        let tc = (pa + pb + pc) / 3.0 - center;
        if (pb - pa).cross(pc - pa).dot(tc) < 0.0 {
            std::mem::swap(&mut pb, &mut pc);
        }
        push_tri(
            mb,
            [pa, pb, pc],
            [
                Vec2::new(0.0, 0.0),
                Vec2::new(1.0, 0.0),
                Vec2::new(0.5, 1.0),
            ],
            palette[idx % palette.len()],
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heavy_citadel_generates_million_plus_triangles_and_valid_batches() {
        let mesh = generate_heavy_citadel_mesh();
        assert_eq!(mesh.ranges.len(), 8);
        assert!(mesh.vertices.iter().all(|v| {
            v.pos.iter().all(|f| f.is_finite()) && v.normal.iter().all(|f| f.is_finite())
        }));

        let (inst_h, batches_h, tris_h) =
            build_heavy_indirect_batches(&mesh, WorkloadPreset::Heavy, 0.5);
        assert!(!inst_h.is_empty());
        assert!(batches_h.len() >= 25);
        assert!(
            tris_h >= 1_500_000,
            "Expected >= 1.5M heavy tris/frame, got {tris_h}"
        );

        let (inst_e, batches_e, tris_e) =
            build_heavy_indirect_batches(&mesh, WorkloadPreset::Extreme, 0.5);
        assert!(inst_e.len() > inst_h.len());
        assert!(batches_e.len() == batches_h.len());
        assert!(
            tris_e >= tris_h * 19 / 10,
            "Extreme ({tris_e}) should roughly double Heavy ({tris_h})"
        );
    }

    #[test]
    fn fast_procedural_pbr_chunk_synthesizes_complete_mip_chains() {
        let chunk = synthesize_streamed_vram_chunk(3, 64);
        assert_eq!(chunk.tex_specs.len(), 3);
        assert_eq!(chunk.tex_specs[0].0, 2048);
        assert_eq!(chunk.tex_specs[0].2.len(), 12); // 2048..1
        assert_eq!(chunk.tex_specs[1].0, 2048);
        assert_eq!(chunk.tex_specs[2].0, 1024);
        assert_eq!(chunk.tex_specs[2].2.len(), 11); // 1024..1
        assert_eq!(chunk.geom_u32_words.len(), 4 * 1024 * 1024);
        assert!(chunk.estimated_bytes >= 60 * 1024 * 1024);
    }
}
