//! Deterministic procedural asset pack (`assets/layerbench_scene.pak`) generator, loader, and verifier.
//!
//! All 3D meshes, mipmapped textures, and 48 kHz audio stems are synthesized purely from code.

use crate::math::{SplitMix64, Vec2, Vec3};
use crate::sha256::{digest, digest_hex};
use std::fs;
use std::path::Path;

pub const PAK_MAGIC: [u8; 4] = *b"LBPK";
pub const PAK_VERSION: u32 = 1;

/// Asset category stored inside `layerbench_scene.pak`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum AssetKind {
    Mesh = 1,
    Texture = 2,
    AudioStem = 3,
    Manifest = 4,
}

impl AssetKind {
    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            1 => Some(Self::Mesh),
            2 => Some(Self::Texture),
            3 => Some(Self::AudioStem),
            4 => Some(Self::Manifest),
            _ => None,
        }
    }
}

/// Single vertex in the procedural 3D architectural scene (64 bytes, 16-byte aligned).
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct SceneVertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub color: [f32; 4],
    /// `[metalness, roughness, material_kind, ao]`
    pub material: [f32; 4],
}

/// Draw group inside the procedural mesh archive.
#[derive(Clone, Copy, Debug)]
pub struct MeshSubRange {
    pub kind_id: u32,
    pub index_start: u32,
    pub index_count: u32,
}

/// Loaded procedural mesh bundle.
#[derive(Clone, Debug)]
pub struct ProceduralMeshBundle {
    pub vertices: Vec<SceneVertex>,
    pub indices: Vec<u32>,
    pub ranges: Vec<MeshSubRange>,
}

/// Procedural mipmapped RGBA8 texture.
#[derive(Clone, Debug)]
pub struct ProceduralTexture {
    pub width: u32,
    pub height: u32,
    pub mips: Vec<Vec<u8>>,
}

/// Parsed PAK directory entry.
#[derive(Clone, Debug)]
pub struct PakEntry {
    pub name: String,
    pub kind: AssetKind,
    pub offset: u64,
    pub size: u64,
    pub sha256: [u8; 32],
}

/// In-memory verified asset pack.
#[derive(Clone, Debug)]
pub struct AssetPack {
    pub raw_bytes: Vec<u8>,
    pub entries: Vec<PakEntry>,
    pub whole_sha256: [u8; 32],
}

impl AssetPack {
    /// Parses and cryptographically verifies all entry checksums inside `raw_bytes`.
    pub fn parse_and_verify(raw_bytes: Vec<u8>) -> Result<Self, String> {
        if raw_bytes.len() < 16 {
            return Err("PAK file too small for header".to_string());
        }
        if raw_bytes[0..4] != PAK_MAGIC {
            return Err("Invalid PAK magic header".to_string());
        }
        let version = u32::from_le_bytes(raw_bytes[4..8].try_into().unwrap());
        if version != PAK_VERSION {
            return Err(format!("Unsupported PAK version: {version}"));
        }
        let entry_count = u32::from_le_bytes(raw_bytes[8..12].try_into().unwrap()) as usize;
        if entry_count == 0 || entry_count > 256 {
            return Err(format!("Invalid PAK entry count: {entry_count}"));
        }

        let mut cursor = 16usize;
        let mut entries = Vec::with_capacity(entry_count);
        for _ in 0..entry_count {
            if cursor + 52 > raw_bytes.len() {
                return Err("Truncated PAK entry table".to_string());
            }
            let name_len =
                u16::from_le_bytes(raw_bytes[cursor..cursor + 2].try_into().unwrap()) as usize;
            let kind = AssetKind::from_u8(raw_bytes[cursor + 2])
                .ok_or_else(|| "Unknown asset kind in PAK".to_string())?;
            let offset = u64::from_le_bytes(raw_bytes[cursor + 4..cursor + 12].try_into().unwrap());
            let size = u64::from_le_bytes(raw_bytes[cursor + 12..cursor + 20].try_into().unwrap());
            let mut sha = [0u8; 32];
            sha.copy_from_slice(&raw_bytes[cursor + 20..cursor + 52]);
            cursor += 52;
            if cursor + name_len > raw_bytes.len() {
                return Err("Truncated PAK entry name".to_string());
            }
            let name = std::str::from_utf8(&raw_bytes[cursor..cursor + name_len])
                .map_err(|_| "Invalid UTF-8 asset name".to_string())?
                .to_string();
            validate_virtual_path(&name)?;
            cursor += name_len;

            let end = offset
                .checked_add(size)
                .ok_or_else(|| "PAK offset overflow".to_string())?;
            if end as usize > raw_bytes.len() || (offset as usize) < 16 {
                return Err(format!("Out-of-bounds PAK payload for {name}"));
            }
            let payload = &raw_bytes[offset as usize..end as usize];
            if digest(payload) != sha {
                return Err(format!("SHA-256 mismatch for PAK entry {name}"));
            }
            entries.push(PakEntry {
                name,
                kind,
                offset,
                size,
                sha256: sha,
            });
        }

        let whole_sha256 = digest(&raw_bytes);
        Ok(Self {
            raw_bytes,
            entries,
            whole_sha256,
        })
    }

    /// Looks up a validated virtual asset path inside the PAK.
    pub fn get_entry_bytes(&self, virtual_path: &str) -> Result<&[u8], String> {
        let clean = validate_virtual_path(virtual_path)?;
        let entry = self
            .entries
            .iter()
            .find(|e| e.name == clean)
            .ok_or_else(|| format!("Asset not found in PAK: {clean}"))?;
        let start = entry.offset as usize;
        let end = start + entry.size as usize;
        Ok(&self.raw_bytes[start..end])
    }
}

/// Rejects path traversal, drive letters, backslashes, null bytes, and empty segments.
pub fn validate_virtual_path(path: &str) -> Result<&str, String> {
    if path.is_empty() {
        return Err("Empty virtual path".to_string());
    }
    if path.contains('\0') || path.contains('\\') || path.contains(':') {
        return Err(format!("Illegal path character in '{path}'"));
    }
    if path.starts_with('/') || path.ends_with('/') {
        return Err(format!(
            "Leading or trailing slash not permitted in '{path}'"
        ));
    }
    for segment in path.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(format!("Path traversal or empty segment in '{path}'"));
        }
        if segment.chars().any(|c| c.is_control()) {
            return Err(format!("Control character in '{path}'"));
        }
    }
    Ok(path)
}

/// Ensures `path` exists (generating `layerbench_scene.pak` deterministically if absent) and verifies it.
pub fn ensure_and_verify_pak(path: &Path) -> Result<AssetPack, String> {
    if !path.exists() {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Failed creating parent dir {}: {e}", parent.display()))?;
        }
        let bytes = build_procedural_pak_bytes();
        fs::write(path, &bytes)
            .map_err(|e| format!("Failed writing PAK {}: {e}", path.display()))?;
    }
    let bytes =
        fs::read(path).map_err(|e| format!("Failed reading PAK {}: {e}", path.display()))?;
    AssetPack::parse_and_verify(bytes)
}

/// Writes a fresh deterministic `assets/layerbench_scene.pak` unconditionally and returns its byte count + SHA-256 hex.
pub fn write_deterministic_pak(path: &Path) -> Result<(usize, String), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed creating parent dir {}: {e}", parent.display()))?;
    }
    let bytes = build_procedural_pak_bytes();
    let hex = digest_hex(&bytes);
    fs::write(path, &bytes).map_err(|e| format!("Failed writing PAK {}: {e}", path.display()))?;
    Ok((bytes.len(), hex))
}

/// Synthesizes the complete deterministic procedural PAK archive (~350-450 KiB).
pub fn build_procedural_pak_bytes() -> Vec<u8> {
    let mesh_bytes = encode_mesh_bundle(&generate_scene_meshes());
    let courtyard_albedo = encode_texture(&generate_courtyard_albedo(128));
    let courtyard_normal = encode_texture(&generate_courtyard_normal(128));
    let bronze_albedo = encode_texture(&generate_bronze_albedo(64));
    let bronze_normal = encode_texture(&generate_bronze_normal(64));
    let pad_stem = encode_audio_stem(48_000, &generate_pad_stem(9_600));
    let chime_stem = encode_audio_stem(48_000, &generate_chime_stem(9_600));
    let breeze_stem = encode_audio_stem(48_000, &generate_breeze_stem(9_600));

    let mut raw_entries: Vec<(&str, AssetKind, Vec<u8>)> = vec![
        (
            "meshes/architectural_scene.bin",
            AssetKind::Mesh,
            mesh_bytes,
        ),
        (
            "textures/courtyard_albedo.tex",
            AssetKind::Texture,
            courtyard_albedo,
        ),
        (
            "textures/courtyard_normal.tex",
            AssetKind::Texture,
            courtyard_normal,
        ),
        (
            "textures/bronze_albedo.tex",
            AssetKind::Texture,
            bronze_albedo,
        ),
        (
            "textures/bronze_normal.tex",
            AssetKind::Texture,
            bronze_normal,
        ),
        ("audio/pad_48k.stem", AssetKind::AudioStem, pad_stem),
        ("audio/chime_48k.stem", AssetKind::AudioStem, chime_stem),
        ("audio/breeze_48k.stem", AssetKind::AudioStem, breeze_stem),
    ];

    let mut manifest = String::from(
        "{\n  \"generator\": \"LayerBench Procedural Asset Synth v1\",\n  \"entries\": [\n",
    );
    for (idx, (name, kind, data)) in raw_entries.iter().enumerate() {
        let sha = digest_hex(data);
        let comma = if idx + 1 < raw_entries.len() { "," } else { "" };
        manifest.push_str(&format!(
            "    {{\"name\": \"{name}\", \"kind\": {}, \"bytes\": {}, \"sha256\": \"{sha}\"}}{comma}\n",
            *kind as u8,
            data.len()
        ));
    }
    manifest.push_str("  ]\n}\n");
    raw_entries.push(("manifest.json", AssetKind::Manifest, manifest.into_bytes()));

    pack_entries(&raw_entries)
}

fn pack_entries(entries: &[(&str, AssetKind, Vec<u8>)]) -> Vec<u8> {
    let header_size = 16usize;
    let table_size: usize = entries.iter().map(|(n, _, _)| 52 + n.len()).sum();
    let mut data_offset = (header_size + table_size) as u64;
    let total_payload: usize = entries.iter().map(|(_, _, d)| d.len()).sum();

    let mut out = Vec::with_capacity(header_size + table_size + total_payload);
    out.extend_from_slice(&PAK_MAGIC);
    out.extend_from_slice(&PAK_VERSION.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());

    for (name, kind, data) in entries {
        let sha = digest(data);
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.push(*kind as u8);
        out.push(0);
        out.extend_from_slice(&data_offset.to_le_bytes());
        out.extend_from_slice(&(data.len() as u64).to_le_bytes());
        out.extend_from_slice(&sha);
        out.extend_from_slice(name.as_bytes());
        data_offset += data.len() as u64;
    }

    for (_, _, data) in entries {
        out.extend_from_slice(data);
    }
    out
}

struct MeshBuilder {
    verts: Vec<SceneVertex>,
    indices: Vec<u32>,
}

#[derive(Clone, Copy)]
struct TriStyle {
    color: [f32; 4],
    material: [f32; 4],
}

/// Generates the architectural courtyard, stepped plinth, columns, faceted centerpiece, rings, and satellites.
pub fn generate_scene_meshes() -> ProceduralMeshBundle {
    let mut mb = MeshBuilder {
        verts: Vec::with_capacity(1400),
        indices: Vec::with_capacity(1400),
    };
    let mut ranges = Vec::with_capacity(5);

    let g0_start = mb.indices.len() as u32;
    // Courtyard tiled deck (2x2 subdivided slabs so near-plane geometry stays well-conditioned)
    for gx in 0..2 {
        for gz in 0..2 {
            let cx = -5.0 + (gx as f32) * 10.0;
            let cz = -5.0 + (gz as f32) * 10.0;
            add_box(
                &mut mb,
                Vec3::new(cx, -0.25, cz),
                Vec3::new(10.0, 0.5, 10.0),
                TriStyle {
                    color: [0.86, 0.78, 0.67, 1.0],
                    material: [0.04, 0.58, 0.0, 1.0],
                },
                Vec2::new(5.0, 5.0),
            );
        }
    }
    add_box(
        &mut mb,
        Vec3::new(0.0, 0.14, 0.0),
        Vec3::new(5.4, 0.28, 5.4),
        TriStyle {
            color: [0.88, 0.80, 0.69, 1.0],
            material: [0.05, 0.48, 1.0, 1.0],
        },
        Vec2::new(2.5, 2.5),
    );
    add_box(
        &mut mb,
        Vec3::new(0.0, 0.36, 0.0),
        Vec3::new(3.6, 0.22, 3.6),
        TriStyle {
            color: [0.80, 0.62, 0.46, 1.0],
            material: [0.08, 0.40, 1.0, 1.0],
        },
        Vec2::new(1.8, 1.8),
    );
    add_prism(
        &mut mb,
        Vec3::new(0.0, 0.48, 0.0),
        1.15,
        0.04,
        16,
        TriStyle {
            color: [0.85, 0.66, 0.36, 1.0],
            material: [0.88, 0.24, 2.0, 1.0],
        },
    );
    let col_offsets = [
        Vec3::new(-4.8, 0.0, -4.8),
        Vec3::new(4.8, 0.0, -4.8),
        Vec3::new(-4.8, 0.0, 4.8),
        Vec3::new(4.8, 0.0, 4.8),
    ];
    for pos in col_offsets {
        add_box(
            &mut mb,
            Vec3::new(pos.x, 0.22, pos.z),
            Vec3::new(0.95, 0.44, 0.95),
            TriStyle {
                color: [0.84, 0.76, 0.65, 1.0],
                material: [0.05, 0.50, 1.0, 1.0],
            },
            Vec2::new(1.0, 1.0),
        );
        add_prism(
            &mut mb,
            Vec3::new(pos.x, 2.04, pos.z),
            0.34,
            3.20,
            8,
            TriStyle {
                color: [0.90, 0.84, 0.74, 1.0],
                material: [0.04, 0.46, 1.0, 1.0],
            },
        );
        add_prism(
            &mut mb,
            Vec3::new(pos.x, 3.42, pos.z),
            0.40,
            0.16,
            8,
            TriStyle {
                color: [0.88, 0.65, 0.34, 1.0],
                material: [0.90, 0.22, 2.0, 1.0],
            },
        );
        add_box(
            &mut mb,
            Vec3::new(pos.x, 3.74, pos.z),
            Vec3::new(0.92, 0.32, 0.92),
            TriStyle {
                color: [0.85, 0.76, 0.64, 1.0],
                material: [0.05, 0.48, 1.0, 1.0],
            },
            Vec2::new(1.0, 1.0),
        );
    }
    ranges.push(MeshSubRange {
        kind_id: 0,
        index_start: g0_start,
        index_count: mb.indices.len() as u32 - g0_start,
    });

    let g1_start = mb.indices.len() as u32;
    add_faceted_icosahedron(&mut mb, Vec3::ZERO, 1.05);
    ranges.push(MeshSubRange {
        kind_id: 1,
        index_start: g1_start,
        index_count: mb.indices.len() as u32 - g1_start,
    });

    let g2_start = mb.indices.len() as u32;
    add_faceted_torus_ring(
        &mut mb,
        1.58,
        0.10,
        20,
        5,
        TriStyle {
            color: [0.92, 0.72, 0.38, 1.0],
            material: [0.92, 0.20, 2.0, 1.0],
        },
    );
    ranges.push(MeshSubRange {
        kind_id: 2,
        index_start: g2_start,
        index_count: mb.indices.len() as u32 - g2_start,
    });

    let g3_start = mb.indices.len() as u32;
    add_faceted_torus_ring(
        &mut mb,
        1.32,
        0.075,
        20,
        5,
        TriStyle {
            color: [0.16, 0.62, 0.74, 1.0],
            material: [0.82, 0.24, 3.0, 1.0],
        },
    );
    ranges.push(MeshSubRange {
        kind_id: 3,
        index_start: g3_start,
        index_count: mb.indices.len() as u32 - g3_start,
    });

    let g4_start = mb.indices.len() as u32;
    let sat_colors = [
        [0.92, 0.38, 0.26, 1.0],
        [0.18, 0.66, 0.72, 1.0],
        [0.94, 0.72, 0.26, 1.0],
        [0.36, 0.50, 0.86, 1.0],
    ];
    for (i, col) in sat_colors.iter().enumerate() {
        let ang = (i as f32) * std::f32::consts::FRAC_PI_2 + std::f32::consts::FRAC_PI_4;
        let offset = Vec3::new(
            ang.cos() * 2.25,
            ((i % 2) as f32 - 0.5) * 0.45,
            ang.sin() * 2.25,
        );
        add_octahedron(
            &mut mb,
            offset,
            0.28,
            0.44,
            TriStyle {
                color: *col,
                material: [0.45, 0.24, 3.0, 1.0],
            },
        );
    }
    ranges.push(MeshSubRange {
        kind_id: 4,
        index_start: g4_start,
        index_count: mb.indices.len() as u32 - g4_start,
    });

    ProceduralMeshBundle {
        vertices: mb.verts,
        indices: mb.indices,
        ranges,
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

fn add_faceted_icosahedron(mb: &mut MeshBuilder, center: Vec3, radius: f32) {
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
    let base_verts: Vec<Vec3> = raw.iter().map(|v| v.normalized()).collect();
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

    let palette = [
        TriStyle {
            color: [0.94, 0.72, 0.34, 1.0],
            material: [0.92, 0.18, 2.0, 1.0],
        },
        TriStyle {
            color: [0.92, 0.37, 0.24, 1.0],
            material: [0.06, 0.26, 3.0, 1.0],
        },
        TriStyle {
            color: [0.15, 0.60, 0.72, 1.0],
            material: [0.78, 0.22, 3.0, 1.0],
        },
        TriStyle {
            color: [0.95, 0.86, 0.70, 1.0],
            material: [0.85, 0.24, 2.0, 1.0],
        },
    ];

    for (f_idx, f) in base_faces.iter().enumerate() {
        let v0 = base_verts[f[0]];
        let v1 = base_verts[f[1]];
        let v2 = base_verts[f[2]];
        let m01 = ((v0 + v1) * 0.5).normalized();
        let m12 = ((v1 + v2) * 0.5).normalized();
        let m20 = ((v2 + v0) * 0.5).normalized();

        let sub_tris = [
            (v0, m01, m20, 0),
            (m01, v1, m12, 1),
            (m20, m12, v2, 2),
            (m01, m12, m20, 3),
        ];

        for (a, b, c, sub_id) in sub_tris {
            let scale = if sub_id == 3 { radius * 1.05 } else { radius };
            let pa = center + a * scale;
            let mut pb = center + b * scale;
            let mut pc = center + c * scale;
            let tri_center = (pa + pb + pc) / 3.0 - center;
            if (pb - pa).cross(pc - pa).dot(tri_center) < 0.0 {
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
                palette[(f_idx + sub_id) % palette.len()],
            );
        }
    }
}

fn add_faceted_torus_ring(
    mb: &mut MeshBuilder,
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
        Vec3::new(u.cos() * r, minor_r * v.sin(), u.sin() * r)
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

fn encode_mesh_bundle(bundle: &ProceduralMeshBundle) -> Vec<u8> {
    let mut out = Vec::with_capacity(
        16 + bundle.ranges.len() * 12 + bundle.vertices.len() * 64 + bundle.indices.len() * 4,
    );
    out.extend_from_slice(b"LBMH");
    out.extend_from_slice(&(bundle.ranges.len() as u32).to_le_bytes());
    out.extend_from_slice(&(bundle.vertices.len() as u32).to_le_bytes());
    out.extend_from_slice(&(bundle.indices.len() as u32).to_le_bytes());
    for r in &bundle.ranges {
        out.extend_from_slice(&r.kind_id.to_le_bytes());
        out.extend_from_slice(&r.index_start.to_le_bytes());
        out.extend_from_slice(&r.index_count.to_le_bytes());
    }
    for v in &bundle.vertices {
        for f in v
            .pos
            .iter()
            .chain(&v.normal)
            .chain(&v.uv)
            .chain(&v.color)
            .chain(&v.material)
        {
            out.extend_from_slice(&f.to_le_bytes());
        }
    }
    for idx in &bundle.indices {
        out.extend_from_slice(&idx.to_le_bytes());
    }
    out
}

/// Decodes a mesh archive loaded from `layerbench_scene.pak`.
pub fn decode_mesh_bundle(bytes: &[u8]) -> Result<ProceduralMeshBundle, String> {
    if bytes.len() < 16 || &bytes[0..4] != b"LBMH" {
        return Err("Invalid LBMH mesh magic".to_string());
    }
    let range_cnt = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
    let vert_cnt = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    let idx_cnt = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let expected = 16 + range_cnt * 12 + vert_cnt * 64 + idx_cnt * 4;
    if bytes.len() != expected {
        return Err("Unexpected LBMH mesh buffer length".to_string());
    }
    let mut pos = 16usize;
    let mut ranges = Vec::with_capacity(range_cnt);
    for _ in 0..range_cnt {
        ranges.push(MeshSubRange {
            kind_id: u32::from_le_bytes(bytes[pos..pos + 4].try_into().unwrap()),
            index_start: u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()),
            index_count: u32::from_le_bytes(bytes[pos + 8..pos + 12].try_into().unwrap()),
        });
        pos += 12;
    }
    let read_f32 = |off: usize| f32::from_le_bytes(bytes[off..off + 4].try_into().unwrap());
    let mut vertices = Vec::with_capacity(vert_cnt);
    for _ in 0..vert_cnt {
        vertices.push(SceneVertex {
            pos: [read_f32(pos), read_f32(pos + 4), read_f32(pos + 8)],
            normal: [read_f32(pos + 12), read_f32(pos + 16), read_f32(pos + 20)],
            uv: [read_f32(pos + 24), read_f32(pos + 28)],
            color: [
                read_f32(pos + 32),
                read_f32(pos + 36),
                read_f32(pos + 40),
                read_f32(pos + 44),
            ],
            material: [
                read_f32(pos + 48),
                read_f32(pos + 52),
                read_f32(pos + 56),
                read_f32(pos + 60),
            ],
        });
        pos += 64;
    }
    let mut indices = Vec::with_capacity(idx_cnt);
    for _ in 0..idx_cnt {
        indices.push(u32::from_le_bytes(bytes[pos..pos + 4].try_into().unwrap()));
        pos += 4;
    }
    Ok(ProceduralMeshBundle {
        vertices,
        indices,
        ranges,
    })
}

/// Generates a warm travertine sandstone & subtle mortar grain 128x128 mipmapped texture.
pub fn generate_courtyard_albedo(size: u32) -> ProceduralTexture {
    let mut base = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let u = x as f32 / size as f32;
            let v = y as f32 / size as f32;
            // Smooth multi-frequency stone variation
            let grain = (u * std::f32::consts::TAU * 2.0).sin() * 0.04
                + (v * std::f32::consts::TAU * 3.0).cos() * 0.03
                + ((u + v) * std::f32::consts::TAU * 5.0).sin() * 0.015;
            // Soft tile seam border near UV 0/1
            let edge_x = u.min(1.0 - u);
            let edge_y = v.min(1.0 - v);
            let seam = if edge_x < 0.025 || edge_y < 0.025 {
                0.78
            } else {
                1.0
            };
            let r = ((0.94 + grain) * seam * 255.0).clamp(0.0, 255.0) as u8;
            let g = ((0.91 + grain * 0.9) * seam * 255.0).clamp(0.0, 255.0) as u8;
            let b = ((0.86 + grain * 0.7) * seam * 255.0).clamp(0.0, 255.0) as u8;
            let idx = ((y * size + x) * 4) as usize;
            base[idx] = r;
            base[idx + 1] = g;
            base[idx + 2] = b;
            base[idx + 3] = 255;
        }
    }
    build_mip_chain(size, size, base, false)
}

/// Generates a beveled tile + stone micro-relief tangent-space normal map.
pub fn generate_courtyard_normal(size: u32) -> ProceduralTexture {
    let mut base = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let u = x as f32 / size as f32;
            let v = y as f32 / size as f32;
            let mut nx = (u * std::f32::consts::TAU * 3.0).cos() * 0.06;
            let mut ny = (v * std::f32::consts::TAU * 3.0).sin() * 0.06;
            if u < 0.03 {
                nx += 0.35;
            } else if u > 0.97 {
                nx -= 0.35;
            }
            if v < 0.03 {
                ny += 0.35;
            } else if v > 0.97 {
                ny -= 0.35;
            }
            let n = Vec3::new(nx, ny, 1.0).normalized();
            let idx = ((y * size + x) * 4) as usize;
            base[idx] = ((n.x * 0.5 + 0.5) * 255.0).clamp(0.0, 255.0) as u8;
            base[idx + 1] = ((n.y * 0.5 + 0.5) * 255.0).clamp(0.0, 255.0) as u8;
            base[idx + 2] = ((n.z * 0.5 + 0.5) * 255.0).clamp(0.0, 255.0) as u8;
            base[idx + 3] = 255;
        }
    }
    build_mip_chain(size, size, base, true)
}

/// Generates an anisotropic brushed metallic albedo texture.
pub fn generate_bronze_albedo(size: u32) -> ProceduralTexture {
    let mut base = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let u = x as f32 / size as f32;
            let v = y as f32 / size as f32;
            let streak = (v * std::f32::consts::TAU * 8.0).sin() * 0.03
                + (u * std::f32::consts::TAU * 2.0).cos() * 0.02;
            let val = ((0.96 + streak) * 255.0).clamp(0.0, 255.0) as u8;
            let idx = ((y * size + x) * 4) as usize;
            base[idx] = val;
            base[idx + 1] = ((val as f32) * 0.98) as u8;
            base[idx + 2] = ((val as f32) * 0.95) as u8;
            base[idx + 3] = 255;
        }
    }
    build_mip_chain(size, size, base, false)
}

/// Generates a brushed metal tangent-space normal map.
pub fn generate_bronze_normal(size: u32) -> ProceduralTexture {
    let mut base = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let u = x as f32 / size as f32;
            let v = y as f32 / size as f32;
            let nx = (u * std::f32::consts::TAU * 2.0).sin() * 0.03;
            let ny = (v * std::f32::consts::TAU * 8.0).cos() * 0.08;
            let n = Vec3::new(nx, ny, 1.0).normalized();
            let idx = ((y * size + x) * 4) as usize;
            base[idx] = ((n.x * 0.5 + 0.5) * 255.0).clamp(0.0, 255.0) as u8;
            base[idx + 1] = ((n.y * 0.5 + 0.5) * 255.0).clamp(0.0, 255.0) as u8;
            base[idx + 2] = ((n.z * 0.5 + 0.5) * 255.0).clamp(0.0, 255.0) as u8;
            base[idx + 3] = 255;
        }
    }
    build_mip_chain(size, size, base, true)
}

fn build_mip_chain(width: u32, height: u32, mip0: Vec<u8>, is_normal: bool) -> ProceduralTexture {
    let mut mips = vec![mip0];
    let mut w = width;
    let mut h = height;
    while w > 1 || h > 1 {
        let nw = (w / 2).max(1);
        let nh = (h / 2).max(1);
        let prev = mips.last().unwrap();
        let mut next = vec![0u8; (nw * nh * 4) as usize];
        for y in 0..nh {
            for x in 0..nw {
                let sx = (x * 2).min(w - 1);
                let sy = (y * 2).min(h - 1);
                let sx1 = (sx + 1).min(w - 1);
                let sy1 = (sy + 1).min(h - 1);
                let p00 = ((sy * w + sx) * 4) as usize;
                let p10 = ((sy * w + sx1) * 4) as usize;
                let p01 = ((sy1 * w + sx) * 4) as usize;
                let p11 = ((sy1 * w + sx1) * 4) as usize;
                let dst = ((y * nw + x) * 4) as usize;
                if is_normal {
                    let avg = |c: usize| {
                        ((prev[p00 + c] as f32
                            + prev[p10 + c] as f32
                            + prev[p01 + c] as f32
                            + prev[p11 + c] as f32)
                            * 0.25
                            / 255.0)
                            * 2.0
                            - 1.0
                    };
                    let n = Vec3::new(avg(0), avg(1), avg(2)).normalized();
                    next[dst] = ((n.x * 0.5 + 0.5) * 255.0).clamp(0.0, 255.0) as u8;
                    next[dst + 1] = ((n.y * 0.5 + 0.5) * 255.0).clamp(0.0, 255.0) as u8;
                    next[dst + 2] = ((n.z * 0.5 + 0.5) * 255.0).clamp(0.0, 255.0) as u8;
                    next[dst + 3] = 255;
                } else {
                    for c in 0..4 {
                        let sum = prev[p00 + c] as u32
                            + prev[p10 + c] as u32
                            + prev[p01 + c] as u32
                            + prev[p11 + c] as u32;
                        next[dst + c] = (sum / 4) as u8;
                    }
                }
            }
        }
        mips.push(next);
        w = nw;
        h = nh;
    }
    ProceduralTexture {
        width,
        height,
        mips,
    }
}

fn encode_texture(tex: &ProceduralTexture) -> Vec<u8> {
    let total_pixels: usize = tex.mips.iter().map(|m| m.len()).sum();
    let mut out = Vec::with_capacity(16 + total_pixels);
    out.extend_from_slice(b"LBTX");
    out.extend_from_slice(&tex.width.to_le_bytes());
    out.extend_from_slice(&tex.height.to_le_bytes());
    out.extend_from_slice(&(tex.mips.len() as u32).to_le_bytes());
    for mip in &tex.mips {
        out.extend_from_slice(mip);
    }
    out
}

/// Decodes a mipmapped texture from `layerbench_scene.pak`.
pub fn decode_texture(bytes: &[u8]) -> Result<ProceduralTexture, String> {
    if bytes.len() < 16 || &bytes[0..4] != b"LBTX" {
        return Err("Invalid LBTX texture magic".to_string());
    }
    let width = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    let height = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
    let mip_count = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let mut pos = 16usize;
    let mut w = width;
    let mut h = height;
    let mut mips = Vec::with_capacity(mip_count);
    for _ in 0..mip_count {
        let len = (w as usize) * (h as usize) * 4;
        if pos + len > bytes.len() {
            return Err("Truncated LBTX mip chain".to_string());
        }
        mips.push(bytes[pos..pos + len].to_vec());
        pos += len;
        w = (w / 2).max(1);
        h = (h / 2).max(1);
    }
    Ok(ProceduralTexture {
        width,
        height,
        mips,
    })
}

fn generate_pad_stem(samples: usize) -> Vec<i16> {
    let sr = 48_000.0f32;
    let freqs = [130.81f32, 196.00, 246.94, 329.63]; // C3, G3, B3, E4 (loop-friendly frequencies)
    (0..samples)
        .map(|i| {
            let t = i as f32 / sr;
            let env = (std::f32::consts::PI * (i as f32 / samples as f32))
                .sin()
                .powf(0.25);
            let mut sum = 0.0f32;
            for (k, &f) in freqs.iter().enumerate() {
                sum += (t * f * std::f32::consts::TAU + (k as f32) * 0.4).sin() * 0.22;
            }
            (sum * env * 28_000.0).clamp(-32767.0, 32767.0) as i16
        })
        .collect()
}

fn generate_chime_stem(samples: usize) -> Vec<i16> {
    let sr = 48_000.0f32;
    (0..samples)
        .map(|i| {
            let t = i as f32 / sr;
            let decay = (-t * 6.5).exp();
            let modulator = (t * 880.0 * std::f32::consts::TAU).sin() * 1.4 * decay;
            let carrier = (t * 587.33 * std::f32::consts::TAU + modulator).sin();
            let shimmer = (t * 1174.66 * std::f32::consts::TAU).sin() * 0.25;
            ((carrier + shimmer) * decay * 24_000.0).clamp(-32767.0, 32767.0) as i16
        })
        .collect()
}

fn generate_breeze_stem(samples: usize) -> Vec<i16> {
    let mut rng = SplitMix64::new(0x4c42_504b_5749_4e44);
    let mut lp1 = 0.0f32;
    let mut lp2 = 0.0f32;
    (0..samples)
        .map(|i| {
            let white = rng.next_f32() * 2.0 - 1.0;
            lp1 += 0.045 * (white - lp1);
            lp2 += 0.025 * (lp1 - lp2);
            let swell = 0.65 + 0.35 * (i as f32 / samples as f32 * std::f32::consts::TAU).sin();
            (lp2 * swell * 36_000.0).clamp(-32767.0, 32767.0) as i16
        })
        .collect()
}

fn encode_audio_stem(sample_rate: u32, pcm: &[i16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(16 + pcm.len() * 2);
    out.extend_from_slice(b"LBAU");
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes()); // mono
    for &s in pcm {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

/// Decodes a 48 kHz mono stem from `layerbench_scene.pak` into normalized `f32` samples.
pub fn decode_audio_stem_f32(bytes: &[u8]) -> Result<(u32, Vec<f32>), String> {
    if bytes.len() < 16 || &bytes[0..4] != b"LBAU" {
        return Err("Invalid LBAU audio magic".to_string());
    }
    let sample_rate = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    let sample_count = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    if bytes.len() != 16 + sample_count * 2 {
        return Err("Invalid LBAU audio byte length".to_string());
    }
    let mut out = Vec::with_capacity(sample_count);
    for i in 0..sample_count {
        let s = i16::from_le_bytes(bytes[16 + i * 2..18 + i * 2].try_into().unwrap());
        out.push(s as f32 / 32768.0);
    }
    Ok((sample_rate, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pak_size_and_roundtrip_verification() {
        let bytes = build_procedural_pak_bytes();
        // Required target range: ~256-512 KiB
        assert!(
            (256 * 1024..=512 * 1024).contains(&bytes.len()),
            "PAK size {} outside 256-512 KiB",
            bytes.len()
        );
        let pak = AssetPack::parse_and_verify(bytes).expect("PAK must verify");
        assert_eq!(pak.entries.len(), 9);
        let mesh = decode_mesh_bundle(
            pak.get_entry_bytes("meshes/architectural_scene.bin")
                .unwrap(),
        )
        .unwrap();
        assert!(!mesh.vertices.is_empty());
        assert_eq!(mesh.ranges.len(), 5);
        let tex = decode_texture(
            pak.get_entry_bytes("textures/courtyard_albedo.tex")
                .unwrap(),
        )
        .unwrap();
        assert_eq!(tex.width, 128);
        assert_eq!(tex.mips.len(), 8);
    }

    #[test]
    fn path_traversal_is_rejected() {
        assert!(validate_virtual_path("../secret.txt").is_err());
        assert!(validate_virtual_path("textures/../../passwd").is_err());
        assert!(validate_virtual_path("C:\\Windows\\win.ini").is_err());
        assert!(validate_virtual_path("/leading/slash").is_err());
        assert!(validate_virtual_path("meshes/ok.bin").is_ok());
    }
}
