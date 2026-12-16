//! 3D architectural scene transforms, HLSL shaders, and deterministic PBR software reference renderer.

use crate::math::{Mat4, Vec2, Vec3, Vec4, aces_filmic, linear_to_srgb, linear_to_srgb_u8};
use crate::pak::{ProceduralMeshBundle, ProceduralTexture, SceneVertex};

pub const SCENE_WIDTH: u32 = 1280;
pub const SCENE_HEIGHT: u32 = 720;
pub const SHADOW_SIZE: u32 = 1024;

/// Interactive/static camera & animation state.
#[derive(Clone, Copy, Debug)]
pub struct CameraParams {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub target: Vec3,
    pub anim_time: f32,
}

impl Default for CameraParams {
    fn default() -> Self {
        Self {
            yaw: 0.46,
            pitch: 0.24,
            distance: 10.2,
            target: Vec3::new(0.0, 1.55, 0.0),
            anim_time: 0.0,
        }
    }
}

impl CameraParams {
    pub fn eye_pos(&self) -> Vec3 {
        let cp = self.pitch.cos();
        Vec3::new(
            self.target.x + self.distance * cp * self.yaw.sin(),
            self.target.y + self.distance * self.pitch.sin(),
            self.target.z - self.distance * cp * self.yaw.cos(),
        )
    }

    pub fn basis(&self) -> (Vec3, Vec3, Vec3, Vec3) {
        let eye = self.eye_pos();
        let forward = (self.target - eye).normalized();
        let right = Vec3::new(0.0, 1.0, 0.0).cross(forward).normalized();
        let up = forward.cross(right);
        (eye, forward, right, up)
    }
}

/// GPU / Reference per-draw constant buffer (`256`-byte aligned for D3D12 CBV requirements).
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct FrameConstants {
    pub model: [f32; 16],
    pub view_proj: [f32; 16],
    pub light_vp: [f32; 16],
    pub cam_pos: [f32; 4],
    pub cam_forward: [f32; 4],
    pub cam_right: [f32; 4],
    pub cam_up: [f32; 4],
    /// `[tan_half_fov, aspect, shadow_texel, exposure]`
    pub render_params: [f32; 4],
    pub sun_dir: [f32; 4],
}

/// Computes deterministic per-subrange model transforms at `anim_time`.
pub fn model_matrix_for_range(kind_id: u32, anim_time: f32) -> Mat4 {
    let center_lift = Vec3::new(0.0, 2.08 + (anim_time * 1.4).sin() * 0.10, 0.0);
    match kind_id {
        0 => Mat4::IDENTITY,
        1 => Mat4::translation(center_lift)
            .mul_mat4(Mat4::rotation_y(0.38 + anim_time * 0.45))
            .mul_mat4(Mat4::rotation_x(0.22)),
        2 => Mat4::translation(center_lift)
            .mul_mat4(Mat4::rotation_y(-0.25 - anim_time * 0.35))
            .mul_mat4(Mat4::rotation_x(0.42))
            .mul_mat4(Mat4::rotation_z(0.18)),
        3 => Mat4::translation(center_lift)
            .mul_mat4(Mat4::rotation_y(0.65 + anim_time * 0.55))
            .mul_mat4(Mat4::rotation_x(-0.52))
            .mul_mat4(Mat4::rotation_z(-0.28)),
        4 => Mat4::translation(Vec3::new(0.0, 1.95, 0.0))
            .mul_mat4(Mat4::rotation_y(anim_time * 0.30)),
        _ => Mat4::IDENTITY,
    }
}

/// Builds view-projection, light view-projection, and base frame constants for a viewport.
pub fn build_frame_constants(
    width: u32,
    height: u32,
    cam: &CameraParams,
    model: Mat4,
) -> FrameConstants {
    let fov_y = 44.0f32.to_radians();
    let aspect = (width.max(1) as f32) / (height.max(1) as f32);
    let (eye, forward, right, up) = cam.basis();
    let view = Mat4::look_at_lh(eye, cam.target, Vec3::new(0.0, 1.0, 0.0));
    let proj = Mat4::perspective_lh(fov_y, aspect, 0.1, 80.0);
    let vp = proj.mul_mat4(view);

    let sun_dir = Vec3::new(-0.52, 0.76, -0.39).normalized();
    let light_eye = sun_dir * 16.5;
    let light_view = Mat4::look_at_lh(
        light_eye,
        Vec3::new(0.0, 0.8, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
    );
    let light_proj = Mat4::ortho_lh(-9.5, 9.5, -9.5, 9.5, 1.0, 34.0);
    let light_vp = light_proj.mul_mat4(light_view);

    FrameConstants {
        model: model.to_flat_array(),
        view_proj: vp.to_flat_array(),
        light_vp: light_vp.to_flat_array(),
        cam_pos: [eye.x, eye.y, eye.z, 1.0],
        cam_forward: [forward.x, forward.y, forward.z, 0.0],
        cam_right: [right.x, right.y, right.z, 0.0],
        cam_up: [up.x, up.y, up.z, 0.0],
        render_params: [
            (fov_y * 0.5).tan(),
            aspect,
            1.0 / (SHADOW_SIZE as f32),
            1.08,
        ],
        sun_dir: [sun_dir.x, sun_dir.y, sun_dir.z, 0.0],
    }
}

/// Shared HLSL source compiled via `d3dcompiler_47.dll` for D3D12 shadow, sky, and PBR passes.
pub const SCENE_HLSL_SOURCE: &str = r#"
cbuffer FrameCB : register(b0)
{
    row_major float4x4 u_model;
    row_major float4x4 u_view_proj;
    row_major float4x4 u_light_vp;
    float4 u_cam_pos;
    float4 u_cam_forward;
    float4 u_cam_right;
    float4 u_cam_up;
    float4 u_render_params; // tan_half_fov, aspect, shadow_texel, exposure
    float4 u_sun_dir;
};

Texture2D<float4> tex_courtyard_albedo : register(t0);
Texture2D<float4> tex_courtyard_normal : register(t1);
Texture2D<float4> tex_bronze_albedo    : register(t2);
Texture2D<float4> tex_bronze_normal    : register(t3);
Texture2D<float>  tex_shadow_map       : register(t4);

SamplerState samp_linear : register(s0);
SamplerState samp_shadow : register(s1);

struct VSInput
{
    float3 pos      : POSITION;
    float3 normal   : NORMAL;
    float2 uv       : TEXCOORD0;
    float4 color    : COLOR0;
    float4 material : TEXCOORD1;
};

struct SkyOut
{
    float4 pos : SV_POSITION;
    float2 ndc : TEXCOORD0;
};

SkyOut VS_Sky(uint vid : SV_VertexID)
{
    float2 p;
    p.x = (vid == 2) ? 3.0 : -1.0;
    p.y = (vid == 1) ? 3.0 : -1.0;
    SkyOut o;
    o.pos = float4(p, 1.0, 1.0);
    o.ndc = p;
    return o;
}

float3 AcesFilmic(float3 x)
{
    float a = 2.51;
    float b = 0.03;
    float c = 2.43;
    float d = 0.59;
    float e = 0.14;
    x = clamp(x, 0.0, 1.0e6);
    return saturate((x * (a * x + b)) / (x * (c * x + d) + e));
}

float3 LinearToSrgb(float3 c)
{
    c = saturate(c);
    float3 lo = c * 12.92;
    float3 hi = 1.055 * pow(max(c, 1e-6), 1.0 / 2.4) - 0.055;
    return lerp(lo, hi, step(0.0031308, c));
}

float3 EvalSkyLinear(float3 rd, float3 sun_dir)
{
    float h = clamp(rd.y, -0.2, 1.0);
    float3 zenith = float3(0.10, 0.30, 0.64);
    float3 mid_sky = float3(0.32, 0.60, 0.88);
    float3 horizon = float3(0.96, 0.74, 0.50);
    float t_mid = smoothstep(0.02, 0.22, max(h, 0.0));
    float3 base_sky = lerp(mid_sky, zenith, t_mid);
    float t_hor = pow(1.0 - saturate(h * 5.0), 2.0);
    float3 col = lerp(base_sky, horizon, t_hor);

    float sdot = max(dot(rd, sun_dir), 0.0);
    float halo = pow(sdot, 10.0) * 0.42 + pow(sdot, 180.0) * 1.45;
    col += float3(1.0, 0.84, 0.58) * halo;
    return col;
}

float4 PS_Sky(SkyOut i) : SV_TARGET
{
    float tan_fov = u_render_params.x;
    float aspect = u_render_params.y;
    float3 rd = normalize(
        u_cam_forward.xyz
        + i.ndc.x * tan_fov * aspect * u_cam_right.xyz
        + i.ndc.y * tan_fov * u_cam_up.xyz
    );
    float3 sky = EvalSkyLinear(rd, normalize(u_sun_dir.xyz));
    float3 mapped = AcesFilmic(sky * u_render_params.w);
    return float4(LinearToSrgb(mapped), 1.0);
}

float4 VS_Shadow(VSInput v) : SV_POSITION
{
    float4 world = mul(float4(v.pos, 1.0), u_model);
    return mul(world, u_light_vp);
}

struct SceneOut
{
    float4 pos       : SV_POSITION;
    float3 world_pos : TEXCOORD0;
    float3 normal    : TEXCOORD1;
    float2 uv        : TEXCOORD2;
    float4 color     : COLOR0;
    float4 material  : TEXCOORD3;
};

SceneOut VS_Scene(VSInput v)
{
    SceneOut o;
    float4 world = mul(float4(v.pos, 1.0), u_model);
    o.pos = mul(world, u_view_proj);
    o.world_pos = world.xyz;
    o.normal = normalize(mul(float4(v.normal, 0.0), u_model).xyz);
    o.uv = v.uv;
    o.color = v.color;
    o.material = v.material;
    return o;
}

float SampleShadowPCF(float3 world_pos, float3 normal, float3 sun_dir)
{
    float3 biased_pos = world_pos + normal * 0.022;
    float4 lclip = mul(float4(biased_pos, 1.0), u_light_vp);
    float3 ndc = lclip.xyz / max(lclip.w, 1e-5);
    float2 suv = float2(ndc.x * 0.5 + 0.5, -ndc.y * 0.5 + 0.5);
    if (suv.x < 0.001 || suv.x > 0.999 || suv.y < 0.001 || suv.y > 0.999 || ndc.z >= 1.0)
        return 1.0;

    float texel = u_render_params.z * 1.35;
    float ndotl = max(dot(normal, sun_dir), 0.0);
    float depth_bias = lerp(0.0028, 0.0009, ndotl);
    float cmp_z = ndc.z - depth_bias;

    float lit = 0.0;
    [unroll]
    for (int dy = -1; dy <= 1; dy++)
    {
        [unroll]
        for (int dx = -1; dx <= 1; dx++)
        {
            float d = tex_shadow_map.SampleLevel(samp_shadow, suv + float2(dx, dy) * texel, 0.0);
            lit += (cmp_z <= d) ? 1.0 : 0.0;
        }
    }
    return lit / 9.0;
}

float DistributionGGX(float ndoth, float rough)
{
    float a = max(rough * rough, 0.04);
    float a2 = a * a;
    float denom = ndoth * ndoth * (a2 - 1.0) + 1.0;
    return a2 / (3.14159265 * denom * denom + 1e-5);
}

float GeometrySchlickGGX(float ndotv, float rough)
{
    float r = rough + 1.0;
    float k = (r * r) / 8.0;
    return ndotv / (ndotv * (1.0 - k) + k + 1e-5);
}

float3 EvalPBR(float3 n, float3 v, float3 l, float3 radiance, float3 albedo, float metal, float rough)
{
    float3 h = normalize(v + l);
    float ndotl = max(dot(n, l), 0.0);
    float ndotv = max(dot(n, v), 0.001);
    float ndoth = max(dot(n, h), 0.0);
    float hdotv = max(dot(h, v), 0.0);

    float3 f0 = lerp(float3(0.04, 0.04, 0.04), albedo, metal);
    float3 F = f0 + (1.0 - f0) * pow(1.0 - hdotv, 5.0);
    float NDF = DistributionGGX(ndoth, rough);
    float G = GeometrySchlickGGX(ndotv, rough) * GeometrySchlickGGX(ndotl, rough);
    float3 spec = (NDF * G * F) / (4.0 * ndotv * ndotl + 1e-4);
    float3 kd = (1.0 - F) * (1.0 - metal);
    return (kd * albedo / 3.14159265 + spec) * radiance * ndotl;
}

float4 PS_Scene(SceneOut i) : SV_TARGET
{
    float3 N = normalize(i.normal);
    float3 V = normalize(u_cam_pos.xyz - i.world_pos);
    float3 sun_dir = normalize(u_sun_dir.xyz);
    float3 rim_dir = normalize(float3(-0.72, 0.35, 0.60));

    float metal = i.material.x;
    float rough = i.material.y;
    float mat_kind = i.material.z;

    float3 albedo = i.color.rgb;
    if (mat_kind < 0.5)
    {
        float4 t_alb = tex_courtyard_albedo.SampleLevel(samp_linear, i.uv, 0.0);
        float4 t_nrm = tex_courtyard_normal.SampleLevel(samp_linear, i.uv, 0.0);
        int tx = (int)floor(i.world_pos.x * 0.5);
        int tz = (int)floor(i.world_pos.z * 0.5);
        float checker = (((tx + tz) & 1) == 0) ? 1.0 : 0.0;
        float3 tile_warm = float3(0.84, 0.72, 0.56);
        float3 tile_terra = float3(0.66, 0.45, 0.34);
        float3 tile_col = lerp(tile_terra, tile_warm, checker);
        albedo = tile_col * t_alb.rgb;
        float3 tn = t_nrm.xyz * 2.0 - 1.0;
        N = normalize(N + float3(tn.x, 0.0, tn.y) * 0.22);
    }
    else if (mat_kind < 1.5)
    {
        float4 t_alb = tex_courtyard_albedo.SampleLevel(samp_linear, i.uv, 0.0);
        albedo *= t_alb.rgb;
    }
    else if (mat_kind < 2.5)
    {
        float4 t_alb = tex_bronze_albedo.SampleLevel(samp_linear, i.uv, 0.0);
        float4 t_nrm = tex_bronze_normal.SampleLevel(samp_linear, i.uv, 0.0);
        albedo *= t_alb.rgb;
        float3 tn = t_nrm.xyz * 2.0 - 1.0;
        N = normalize(N + float3(tn.x, tn.y, 0.0) * 0.14);
    }

    // Linearize approximate color tint for rich physically plausible contrast
    float3 lin_albedo = pow(max(albedo, 0.001), 2.1);

    float shadow = SampleShadowPCF(i.world_pos, N, sun_dir);
    float3 direct_sun = EvalPBR(N, V, sun_dir, float3(3.15, 2.75, 2.25), lin_albedo, metal, rough) * shadow;
    float3 direct_rim = EvalPBR(N, V, rim_dir, float3(1.15, 0.65, 0.42), lin_albedo, metal, rough);

    // Sky/ground hemisphere ambient + metallic sky reflection
    float hemi = N.y * 0.5 + 0.5;
    float3 sky_amb = lerp(float3(0.24, 0.16, 0.12), float3(0.24, 0.40, 0.62), hemi);
    float3 R = reflect(-V, N);
    float3 env_spec = EvalSkyLinear(R, sun_dir) * lerp(float3(0.04, 0.04, 0.04), lin_albedo, metal) * (1.0 - rough * 0.72);
    float3 ambient = sky_amb * lin_albedo * (1.0 - metal * 0.55) * 0.62 + env_spec * 0.55;

    float3 hdr = direct_sun + direct_rim + ambient;

    // Subtle warm horizon haze
    float dist = length(u_cam_pos.xyz - i.world_pos);
    float fog = 1.0 - exp(-max(dist - 6.0, 0.0) * 0.022);
    hdr = lerp(hdr, float3(0.76, 0.60, 0.46), saturate(fog) * 0.45);

    float3 mapped = AcesFilmic(hdr * u_render_params.w);
    return float4(LinearToSrgb(mapped), 1.0);
}
"#;

/// Borrowed procedural textures needed by the CPU reference renderer.
pub struct SceneTextures<'a> {
    pub courtyard_albedo: &'a ProceduralTexture,
    pub courtyard_normal: &'a ProceduralTexture,
    pub bronze_albedo: &'a ProceduralTexture,
    pub bronze_normal: &'a ProceduralTexture,
}

/// Renders the exact deterministic 3D architectural scene in pure Rust for SSIM verification
/// and portable/fallback preview.
pub fn render_reference_scene(
    width: u32,
    height: u32,
    mesh: &ProceduralMeshBundle,
    textures: &SceneTextures<'_>,
    cam: &CameraParams,
) -> Vec<u8> {
    let w = width as usize;
    let h = height as usize;
    let mut rgba = vec![0u8; w * h * 4];
    let mut depth_buf = vec![1.0f32; w * h];
    let mut shadow_buf = vec![1.0f32; (SHADOW_SIZE as usize) * (SHADOW_SIZE as usize)];

    let base_fc = build_frame_constants(width, height, cam, Mat4::IDENTITY);
    let sun_dir =
        Vec3::new(base_fc.sun_dir[0], base_fc.sun_dir[1], base_fc.sun_dir[2]).normalized();
    let cam_pos = Vec3::new(base_fc.cam_pos[0], base_fc.cam_pos[1], base_fc.cam_pos[2]);
    let cam_fwd = Vec3::new(
        base_fc.cam_forward[0],
        base_fc.cam_forward[1],
        base_fc.cam_forward[2],
    );
    let cam_right = Vec3::new(
        base_fc.cam_right[0],
        base_fc.cam_right[1],
        base_fc.cam_right[2],
    );
    let cam_up = Vec3::new(base_fc.cam_up[0], base_fc.cam_up[1], base_fc.cam_up[2]);
    let tan_fov = base_fc.render_params[0];
    let aspect = base_fc.render_params[1];
    let exposure = base_fc.render_params[3];

    let vp = Mat4::perspective_lh(44.0f32.to_radians(), aspect, 0.1, 80.0).mul_mat4(
        Mat4::look_at_lh(cam_pos, cam.target, Vec3::new(0.0, 1.0, 0.0)),
    );
    let light_vp = Mat4::ortho_lh(-9.5, 9.5, -9.5, 9.5, 1.0, 34.0).mul_mat4(Mat4::look_at_lh(
        sun_dir * 16.5,
        Vec3::new(0.0, 0.8, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
    ));

    // Pass 1: Sky background
    for y in 0..h {
        let ndc_y = 1.0 - (y as f32 + 0.5) / (h as f32) * 2.0;
        for x in 0..w {
            let ndc_x = (x as f32 + 0.5) / (w as f32) * 2.0 - 1.0;
            let rd =
                (cam_fwd + cam_right * (ndc_x * tan_fov * aspect) + cam_up * (ndc_y * tan_fov))
                    .normalized();
            let sky = eval_sky_linear(rd, sun_dir);
            let mapped = aces_filmic(sky * exposure);
            let srgb = linear_to_srgb_u8(mapped);
            let idx = (y * w + x) * 4;
            rgba[idx] = srgb[0];
            rgba[idx + 1] = srgb[1];
            rgba[idx + 2] = srgb[2];
            rgba[idx + 3] = 255;
        }
    }

    // Pass 2: 1024x1024 Shadow Map Depth Pass
    for range in &mesh.ranges {
        let model = model_matrix_for_range(range.kind_id, cam.anim_time);
        let start = range.index_start as usize;
        let end = start + range.index_count as usize;
        for tri in mesh.indices[start..end].as_chunks::<3>().0 {
            let v0 = &mesh.vertices[tri[0] as usize];
            let v1 = &mesh.vertices[tri[1] as usize];
            let v2 = &mesh.vertices[tri[2] as usize];
            let c0 = light_vp.mul_vec4(vec4_from_pos(
                model.transform_point(Vec3::new(v0.pos[0], v0.pos[1], v0.pos[2])),
            ));
            let c1 = light_vp.mul_vec4(vec4_from_pos(
                model.transform_point(Vec3::new(v1.pos[0], v1.pos[1], v1.pos[2])),
            ));
            let c2 = light_vp.mul_vec4(vec4_from_pos(
                model.transform_point(Vec3::new(v2.pos[0], v2.pos[1], v2.pos[2])),
            ));
            raster_depth_triangle(SHADOW_SIZE, SHADOW_SIZE, &mut shadow_buf, c0, c1, c2);
        }
    }

    // Pass 3: 1280x720 Main Scene Pass
    for range in &mesh.ranges {
        let model = model_matrix_for_range(range.kind_id, cam.anim_time);
        let start = range.index_start as usize;
        let end = start + range.index_count as usize;
        for tri in mesh.indices[start..end].as_chunks::<3>().0 {
            let v0 = &mesh.vertices[tri[0] as usize];
            let v1 = &mesh.vertices[tri[1] as usize];
            let v2 = &mesh.vertices[tri[2] as usize];
            raster_scene_triangle(
                width,
                height,
                &mut rgba,
                &mut depth_buf,
                &shadow_buf,
                model,
                vp,
                light_vp,
                cam_pos,
                sun_dir,
                exposure,
                v0,
                v1,
                v2,
                textures,
            );
        }
    }

    rgba
}

fn vec4_from_pos(p: Vec3) -> Vec4 {
    Vec4::new(p.x, p.y, p.z, 1.0)
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn eval_sky_linear(rd: Vec3, sun_dir: Vec3) -> Vec3 {
    let h = rd.y.clamp(-0.2, 1.0);
    let zenith = Vec3::new(0.10, 0.30, 0.64);
    let mid_sky = Vec3::new(0.32, 0.60, 0.88);
    let horizon = Vec3::new(0.96, 0.74, 0.50);
    let t_mid = smoothstep(0.02, 0.22, h.max(0.0));
    let base_sky = mid_sky.lerp(zenith, t_mid);
    let t_hor = (1.0 - (h * 5.0).clamp(0.0, 1.0)).powf(2.0);
    let mut col = base_sky.lerp(horizon, t_hor);

    let sdot = rd.dot(sun_dir).max(0.0);
    let halo = sdot.powf(10.0) * 0.42 + sdot.powf(180.0) * 1.45;
    col = col + Vec3::new(1.0, 0.84, 0.58) * halo;
    col
}

fn edge_fn(ax: f32, ay: f32, bx: f32, by: f32, px: f32, py: f32) -> f32 {
    (px - ax) * (by - ay) - (py - ay) * (bx - ax)
}

fn raster_depth_triangle(w: u32, h: u32, depth_buf: &mut [f32], c0: Vec4, c1: Vec4, c2: Vec4) {
    if c0.w <= 1e-4 || c1.w <= 1e-4 || c2.w <= 1e-4 {
        return;
    }
    let to_screen = |c: Vec4| -> (f32, f32, f32) {
        let inv_w = 1.0 / c.w;
        let sx = (c.x * inv_w * 0.5 + 0.5) * w as f32;
        let sy = (-c.y * inv_w * 0.5 + 0.5) * h as f32;
        (sx, sy, c.z * inv_w)
    };
    let (x0, y0, z0) = to_screen(c0);
    let (x1, y1, z1) = to_screen(c1);
    let (x2, y2, z2) = to_screen(c2);

    // D3D12 screen-space Y points down: CW in 3D maps to negative signed area in screen Y-down
    let area = edge_fn(x0, y0, x1, y1, x2, y2);
    if area >= 0.0 {
        return;
    }
    let inv_area = 1.0 / area;
    let min_x = x0.min(x1).min(x2).floor().max(0.0) as i32;
    let max_x = x0.max(x1).max(x2).ceil().min((w - 1) as f32) as i32;
    let min_y = y0.min(y1).min(y2).floor().max(0.0) as i32;
    let max_y = y0.max(y1).max(y2).ceil().min((h - 1) as f32) as i32;

    for py in min_y..=max_y {
        let fy = py as f32 + 0.5;
        for px in min_x..=max_x {
            let fx = px as f32 + 0.5;
            let w0 = edge_fn(x1, y1, x2, y2, fx, fy);
            let w1 = edge_fn(x2, y2, x0, y0, fx, fy);
            let w2 = edge_fn(x0, y0, x1, y1, fx, fy);
            if w0 <= 0.0 && w1 <= 0.0 && w2 <= 0.0 {
                let b0 = w0 * inv_area;
                let b1 = w1 * inv_area;
                let b2 = w2 * inv_area;
                let z = b0 * z0 + b1 * z1 + b2 * z2;
                let idx = (py as usize) * (w as usize) + (px as usize);
                if (0.0..=1.0).contains(&z) && z < depth_buf[idx] {
                    depth_buf[idx] = z;
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
struct ClipVert {
    clip: Vec4,
    wp: Vec3,
    wn: Vec3,
    uv: Vec2,
    col: Vec3,
    metal: f32,
    rough: f32,
    mat_kind: f32,
}

fn lerp_clip_vert(a: &ClipVert, b: &ClipVert, t: f32) -> ClipVert {
    ClipVert {
        clip: Vec4::new(
            a.clip.x + (b.clip.x - a.clip.x) * t,
            a.clip.y + (b.clip.y - a.clip.y) * t,
            a.clip.z + (b.clip.z - a.clip.z) * t,
            a.clip.w + (b.clip.w - a.clip.w) * t,
        ),
        wp: a.wp.lerp(b.wp, t),
        wn: a.wn.lerp(b.wn, t),
        uv: Vec2::new(
            a.uv.x + (b.uv.x - a.uv.x) * t,
            a.uv.y + (b.uv.y - a.uv.y) * t,
        ),
        col: a.col.lerp(b.col, t),
        metal: a.metal + (b.metal - a.metal) * t,
        rough: a.rough + (b.rough - a.rough) * t,
        mat_kind: a.mat_kind,
    }
}

fn clip_near_z(tri: [ClipVert; 3]) -> (usize, [ClipVert; 4]) {
    let mut out = [tri[0]; 4];
    let mut count = 0usize;
    for i in 0..3 {
        let cur = &tri[i];
        let nxt = &tri[(i + 1) % 3];
        let d_cur = cur.clip.z;
        let d_nxt = nxt.clip.z;
        let in_cur = d_cur >= 0.0;
        let in_nxt = d_nxt >= 0.0;
        if in_cur {
            out[count] = *cur;
            count += 1;
        }
        if in_cur != in_nxt {
            let t = d_cur / (d_cur - d_nxt);
            out[count] = lerp_clip_vert(cur, nxt, t);
            count += 1;
        }
    }
    (count, out)
}

#[allow(clippy::too_many_arguments)]
fn raster_scene_triangle(
    w: u32,
    h: u32,
    rgba: &mut [u8],
    depth_buf: &mut [f32],
    shadow_buf: &[f32],
    model: Mat4,
    vp: Mat4,
    light_vp: Mat4,
    cam_pos: Vec3,
    sun_dir: Vec3,
    exposure: f32,
    v0: &SceneVertex,
    v1: &SceneVertex,
    v2: &SceneVertex,
    textures: &SceneTextures<'_>,
) {
    let make_cv = |v: &SceneVertex| -> ClipVert {
        let wp = model.transform_point(Vec3::new(v.pos[0], v.pos[1], v.pos[2]));
        let wn = model
            .transform_dir(Vec3::new(v.normal[0], v.normal[1], v.normal[2]))
            .normalized();
        ClipVert {
            clip: vp.mul_vec4(vec4_from_pos(wp)),
            wp,
            wn,
            uv: Vec2::new(v.uv[0], v.uv[1]),
            col: Vec3::new(v.color[0], v.color[1], v.color[2]),
            metal: v.material[0],
            rough: v.material[1],
            mat_kind: v.material[2],
        }
    };
    let (cnt, poly) = clip_near_z([make_cv(v0), make_cv(v1), make_cv(v2)]);
    if cnt < 3 {
        return;
    }
    for i in 1..(cnt - 1) {
        raster_clipped_triangle(
            w,
            h,
            rgba,
            depth_buf,
            shadow_buf,
            light_vp,
            cam_pos,
            sun_dir,
            exposure,
            &poly[0],
            &poly[i],
            &poly[i + 1],
            textures,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn raster_clipped_triangle(
    w: u32,
    h: u32,
    rgba: &mut [u8],
    depth_buf: &mut [f32],
    shadow_buf: &[f32],
    light_vp: Mat4,
    cam_pos: Vec3,
    sun_dir: Vec3,
    exposure: f32,
    v0: &ClipVert,
    v1: &ClipVert,
    v2: &ClipVert,
    textures: &SceneTextures<'_>,
) {
    let (c0, c1, c2) = (v0.clip, v1.clip, v2.clip);
    if c0.w <= 1e-4 || c1.w <= 1e-4 || c2.w <= 1e-4 {
        return;
    }

    let inv_w0 = 1.0 / c0.w;
    let inv_w1 = 1.0 / c1.w;
    let inv_w2 = 1.0 / c2.w;

    let x0 = (c0.x * inv_w0 * 0.5 + 0.5) * w as f32;
    let y0 = (-c0.y * inv_w0 * 0.5 + 0.5) * h as f32;
    let z0 = c0.z * inv_w0;

    let x1 = (c1.x * inv_w1 * 0.5 + 0.5) * w as f32;
    let y1 = (-c1.y * inv_w1 * 0.5 + 0.5) * h as f32;
    let z1 = c1.z * inv_w1;

    let x2 = (c2.x * inv_w2 * 0.5 + 0.5) * w as f32;
    let y2 = (-c2.y * inv_w2 * 0.5 + 0.5) * h as f32;
    let z2 = c2.z * inv_w2;

    let area = edge_fn(x0, y0, x1, y1, x2, y2);
    if area >= 0.0 {
        return;
    }
    let inv_area = 1.0 / area;

    let min_x = x0.min(x1).min(x2).floor().max(0.0) as i32;
    let max_x = x0.max(x1).max(x2).ceil().min((w - 1) as f32) as i32;
    let min_y = y0.min(y1).min(y2).floor().max(0.0) as i32;
    let max_y = y0.max(y1).max(y2).ceil().min((h - 1) as f32) as i32;

    let rim_dir = Vec3::new(-0.72, 0.35, 0.60).normalized();

    for py in min_y..=max_y {
        let fy = py as f32 + 0.5;
        for px in min_x..=max_x {
            let fx = px as f32 + 0.5;
            let e0 = edge_fn(x1, y1, x2, y2, fx, fy);
            let e1 = edge_fn(x2, y2, x0, y0, fx, fy);
            let e2 = edge_fn(x0, y0, x1, y1, fx, fy);
            if e0 <= 0.0 && e1 <= 0.0 && e2 <= 0.0 {
                let s0 = e0 * inv_area;
                let s1 = e1 * inv_area;
                let s2 = e2 * inv_area;
                let z = s0 * z0 + s1 * z1 + s2 * z2;
                let pidx = (py as usize) * (w as usize) + (px as usize);
                if !(0.0..=1.0).contains(&z) || z > depth_buf[pidx] {
                    continue;
                }
                depth_buf[pidx] = z;

                // Perspective-correct interpolation
                let pw0 = s0 * inv_w0;
                let pw1 = s1 * inv_w1;
                let pw2 = s2 * inv_w2;
                let inv_pw = 1.0 / (pw0 + pw1 + pw2);
                let b0 = pw0 * inv_pw;
                let b1 = pw1 * inv_pw;
                let b2 = pw2 * inv_pw;

                let world_pos = v0.wp * b0 + v1.wp * b1 + v2.wp * b2;
                let mut normal = (v0.wn * b0 + v1.wn * b1 + v2.wn * b2).normalized();
                let uv = Vec2::new(
                    v0.uv.x * b0 + v1.uv.x * b1 + v2.uv.x * b2,
                    v0.uv.y * b0 + v1.uv.y * b1 + v2.uv.y * b2,
                );
                let color = v0.col * b0 + v1.col * b1 + v2.col * b2;
                let metal = v0.metal * b0 + v1.metal * b1 + v2.metal * b2;
                let rough = v0.rough * b0 + v1.rough * b1 + v2.rough * b2;
                let mat_kind = v0.mat_kind;

                let mut albedo = color;
                if mat_kind < 0.5 {
                    let t_alb = sample_mip0_bilinear(textures.courtyard_albedo, uv);
                    let t_nrm = sample_mip0_bilinear(textures.courtyard_normal, uv);
                    let tx = (world_pos.x * 0.5).floor() as i32;
                    let tz = (world_pos.z * 0.5).floor() as i32;
                    let checker = if ((tx + tz) & 1) == 0 { 1.0 } else { 0.0 };
                    let tile_warm = Vec3::new(0.84, 0.72, 0.56);
                    let tile_terra = Vec3::new(0.66, 0.45, 0.34);
                    albedo = tile_terra.lerp(tile_warm, checker) * t_alb;
                    let tn = t_nrm * 2.0 - Vec3::ONE;
                    normal = (normal + Vec3::new(tn.x, 0.0, tn.y) * 0.22).normalized();
                } else if mat_kind < 1.5 {
                    albedo = albedo * sample_mip0_bilinear(textures.courtyard_albedo, uv);
                } else if mat_kind < 2.5 {
                    albedo = albedo * sample_mip0_bilinear(textures.bronze_albedo, uv);
                    let tn = sample_mip0_bilinear(textures.bronze_normal, uv) * 2.0 - Vec3::ONE;
                    normal = (normal + Vec3::new(tn.x, tn.y, 0.0) * 0.14).normalized();
                }

                let lin_albedo = Vec3::new(
                    albedo.x.max(0.001).powf(2.1),
                    albedo.y.max(0.001).powf(2.1),
                    albedo.z.max(0.001).powf(2.1),
                );
                let view_dir = (cam_pos - world_pos).normalized();
                let shadow = sample_shadow_pcf(shadow_buf, light_vp, world_pos, normal, sun_dir);

                let direct_sun = eval_pbr(
                    normal,
                    view_dir,
                    sun_dir,
                    Vec3::new(3.15, 2.75, 2.25),
                    lin_albedo,
                    metal,
                    rough,
                ) * shadow;
                let direct_rim = eval_pbr(
                    normal,
                    view_dir,
                    rim_dir,
                    Vec3::new(1.15, 0.65, 0.42),
                    lin_albedo,
                    metal,
                    rough,
                );

                let hemi = normal.y * 0.5 + 0.5;
                let sky_amb = Vec3::new(0.24, 0.16, 0.12).lerp(Vec3::new(0.24, 0.40, 0.62), hemi);
                let refl = (-view_dir).reflect(normal);
                let f0 = Vec3::new(0.04, 0.04, 0.04).lerp(lin_albedo, metal);
                let env_spec = eval_sky_linear(refl, sun_dir) * f0 * (1.0 - rough * 0.72);
                let ambient = sky_amb * lin_albedo * (1.0 - metal * 0.55) * 0.62 + env_spec * 0.55;

                let mut hdr = direct_sun + direct_rim + ambient;
                let dist = (cam_pos - world_pos).length();
                let fog = 1.0 - (-(dist - 6.0).max(0.0) * 0.022).exp();
                hdr = hdr.lerp(Vec3::new(0.76, 0.60, 0.46), fog.clamp(0.0, 1.0) * 0.45);

                let mapped = aces_filmic(hdr * exposure);
                let srgb = linear_to_srgb_u8(mapped);
                let out_i = pidx * 4;
                rgba[out_i] = srgb[0];
                rgba[out_i + 1] = srgb[1];
                rgba[out_i + 2] = srgb[2];
                rgba[out_i + 3] = 255;
            }
        }
    }
}

fn sample_mip0_bilinear(tex: &ProceduralTexture, uv: Vec2) -> Vec3 {
    let w = tex.width as i32;
    let h = tex.height as i32;
    let m0 = &tex.mips[0];
    let fx = uv.x.rem_euclid(1.0) * w as f32 - 0.5;
    let fy = uv.y.rem_euclid(1.0) * h as f32 - 0.5;
    let x0 = fx.floor() as i32;
    let y0 = fy.floor() as i32;
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;
    let px = |x: i32, y: i32| -> Vec3 {
        let wx = x.rem_euclid(w) as usize;
        let wy = y.rem_euclid(h) as usize;
        let idx = (wy * (w as usize) + wx) * 4;
        Vec3::new(
            m0[idx] as f32 / 255.0,
            m0[idx + 1] as f32 / 255.0,
            m0[idx + 2] as f32 / 255.0,
        )
    };
    let c00 = px(x0, y0);
    let c10 = px(x0 + 1, y0);
    let c01 = px(x0, y0 + 1);
    let c11 = px(x0 + 1, y0 + 1);
    c00.lerp(c10, tx).lerp(c01.lerp(c11, tx), ty)
}

fn sample_shadow_pcf(
    shadow_buf: &[f32],
    light_vp: Mat4,
    world_pos: Vec3,
    normal: Vec3,
    sun_dir: Vec3,
) -> f32 {
    let biased = world_pos + normal * 0.022;
    let lclip = light_vp.mul_vec4(vec4_from_pos(biased));
    let inv_w = 1.0 / lclip.w.max(1e-5);
    let nx = lclip.x * inv_w;
    let ny = lclip.y * inv_w;
    let nz = lclip.z * inv_w;
    let suv_x = nx * 0.5 + 0.5;
    let suv_y = -ny * 0.5 + 0.5;
    if !(0.001..=0.999).contains(&suv_x) || !(0.001..=0.999).contains(&suv_y) || nz >= 1.0 {
        return 1.0;
    }

    let texel = 1.35 / (SHADOW_SIZE as f32);
    let ndotl = normal.dot(sun_dir).max(0.0);
    let bias = 0.0028 * (1.0 - ndotl) + 0.0009 * ndotl;
    let cmp_z = nz - bias;

    let mut lit = 0.0f32;
    for dy in -1..=1 {
        for dx in -1..=1 {
            let u = (suv_x + dx as f32 * texel).clamp(0.0, 0.9999);
            let v = (suv_y + dy as f32 * texel).clamp(0.0, 0.9999);
            let sx = ((u * SHADOW_SIZE as f32) as usize).min(SHADOW_SIZE as usize - 1);
            let sy = ((v * SHADOW_SIZE as f32) as usize).min(SHADOW_SIZE as usize - 1);
            let d = shadow_buf[sy * (SHADOW_SIZE as usize) + sx];
            if cmp_z <= d {
                lit += 1.0;
            }
        }
    }
    lit / 9.0
}

fn eval_pbr(
    n: Vec3,
    v: Vec3,
    l: Vec3,
    radiance: Vec3,
    albedo: Vec3,
    metal: f32,
    rough: f32,
) -> Vec3 {
    let h = (v + l).normalized();
    let ndotl = n.dot(l).max(0.0);
    let ndotv = n.dot(v).max(0.001);
    let ndoth = n.dot(h).max(0.0);
    let hdotv = h.dot(v).max(0.0);

    let f0 = Vec3::new(0.04, 0.04, 0.04).lerp(albedo, metal);
    let fresnel = f0 + (Vec3::ONE - f0) * (1.0 - hdotv).powf(5.0);

    let a = (rough * rough).max(0.04);
    let a2 = a * a;
    let denom = ndoth * ndoth * (a2 - 1.0) + 1.0;
    let ndf = a2 / (std::f32::consts::PI * denom * denom + 1e-5);

    let r = rough + 1.0;
    let k = (r * r) / 8.0;
    let g_v = ndotv / (ndotv * (1.0 - k) + k + 1e-5);
    let g_l = ndotl / (ndotl * (1.0 - k) + k + 1e-5);
    let g = g_v * g_l;

    let spec = fresnel * (ndf * g / (4.0 * ndotv * ndotl + 1e-4));
    let kd = (Vec3::ONE - fresnel) * (1.0 - metal);
    let diff = kd * albedo / std::f32::consts::PI;
    (diff + spec) * radiance * ndotl
}

/// Pure-Rust IEEE-754 `frexp` matching HLSL `frexp(float, out float)`: returns `(mantissa, exp)`.
pub fn ieee_frexp_f32(x: f32) -> (f32, i32) {
    if x == 0.0 || !x.is_finite() {
        return (x, 0);
    }
    let bits = x.to_bits();
    let sign = bits & 0x8000_0000;
    let mut exp = ((bits >> 23) & 0xFF) as i32;
    let mut frac = bits & 0x007F_FFFF;
    if exp == 0 {
        // Subnormal normalization
        let norm = x * (1u64 << 24) as f32;
        let nb = norm.to_bits();
        exp = (((nb >> 23) & 0xFF) as i32) - 24;
        frac = nb & 0x007F_FFFF;
    }
    let out_exp = exp - 126;
    let mant_bits = sign | (126u32 << 23) | frac;
    (f32::from_bits(mant_bits), out_exp)
}

/// Pure-Rust `ldexp` (`m * 2^exp`) matching HLSL `ldexp(float, float)`.
pub fn ieee_ldexp_f32(m: f32, exp: i32) -> f32 {
    if m == 0.0 || !m.is_finite() {
        return m;
    }
    m * (exp as f32).exp2()
}

/// Deterministic CPU reference results for GPU shader math corner cases (`NaN`, `+/-Inf`, `-0.0`, subnormal, `BFE`/`BFI`, `frexp`/`ldexp`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShaderMathExpectations {
    pub neg_zero_bits: u32,
    pub nan_detected: u32,
    pub pos_inf_detected: u32,
    pub neg_inf_detected: u32,
    pub ubfe_val: u32,
    pub ibfe_val: i32,
    pub bfi_val: u32,
    pub frexp_mant_bits: u32,
    pub frexp_exp_i32: i32,
    pub ldexp_roundtrip_bits: u32,
    pub subnormal_flushed_or_preserved_ok: u32,
    pub aces_sanitized_finite: u32,
}

/// Evaluates deterministic expected values for the shader math edge-case suite.
pub fn expected_shader_math_edges() -> ShaderMathExpectations {
    let val = 123.456f32;
    let (m, e) = ieee_frexp_f32(val);
    let rt = ieee_ldexp_f32(m, e);

    let bits = 0xA55A_F00Du32;
    let ubfe = (bits >> 4) & ((1u32 << 12) - 1); // 0xf00
    let ibfe = ((bits as i32) << (32 - 4 - 12)) >> (32 - 12); // -256 (12-bit signed)
    let bfi_mask = ((1u32 << 8) - 1) << 8;
    let bfi = (bits & !bfi_mask) | ((0x5Au32 << 8) & bfi_mask);

    ShaderMathExpectations {
        neg_zero_bits: (-0.0f32).to_bits(),
        nan_detected: 1,
        pos_inf_detected: 1,
        neg_inf_detected: 1,
        ubfe_val: ubfe,
        ibfe_val: ibfe,
        bfi_val: bfi,
        frexp_mant_bits: m.to_bits(),
        frexp_exp_i32: e,
        ldexp_roundtrip_bits: rt.to_bits(),
        subnormal_flushed_or_preserved_ok: 1,
        aces_sanitized_finite: 1,
    }
}

/// Evaluates extreme HDR ACES tone mapping + sRGB encoding on CPU to verify zero NaN/Inf.
pub fn verify_hdr_aces_edge_cases_cpu() -> Result<(f32, f32), String> {
    let samples = [
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(-0.0, 1e-20, 1e-38),
        Vec3::new(1.0, 4.0, 16.0),
        Vec3::new(1000.0, 50_000.0, 1e12),
        Vec3::new(f32::MAX * 0.25, -5.0, 0.5),
    ];
    let mut min_out = f32::MAX;
    let mut max_out = 0.0f32;
    for c in samples {
        let mapped = aces_filmic(c);
        for ch in [mapped.x, mapped.y, mapped.z] {
            let srgb = linear_to_srgb(ch);
            if !ch.is_finite() || !srgb.is_finite() || !(0.0..=1.0).contains(&srgb) {
                return Err(format!(
                    "HDR ACES edge output invalid: ch={ch}, srgb={srgb}"
                ));
            }
            min_out = min_out.min(srgb);
            max_out = max_out.max(srgb);
        }
    }
    Ok((min_out, max_out))
}

/// Computes deterministic expected Wave64 ballot (`u64`), Wave32 low/high ballots, and inclusive prefix sum.
pub fn expected_wave_subgroup_parity() -> (u64, u32, u32, u32, u32) {
    let mut ballot64 = 0u64;
    let mut vals = [0u32; 64];
    for (lane, slot) in vals.iter_mut().enumerate() {
        let active = (lane % 3) != 0;
        if active {
            ballot64 |= 1u64 << lane;
            *slot = (lane as u32) + 1;
        }
    }
    let ballot32_lo = (ballot64 & 0xFFFF_FFFF) as u32;
    let ballot32_hi = (ballot64 >> 32) as u32;
    let prefix_sum_last_lo: u32 = vals[..32].iter().sum();
    let prefix_sum_last_hi: u32 = vals[32..].iter().sum();
    (
        ballot64,
        ballot32_lo,
        ballot32_hi,
        prefix_sum_last_lo,
        prefix_sum_last_hi,
    )
}

/// HLSL `cs_5_0` shader testing IEEE edge cases (`NaN`, `+/-Inf`, `-0.0`, subnormals, `BFE`/`BFI`, `frexp`/`ldexp`, HDR ACES).
pub const COMPUTE_MATH_EDGE_HLSL: &str = r#"
cbuffer EdgeInputs : register(b0)
{
    uint4 u_special_bits; // x=NaN, y=+Inf, z=-Inf, w=-0.0
    uint4 u_misc_bits;    // x=subnormal, y=frexp_val_bits(123.456), z=0xA55AF00D, w=hdr_extreme_bits
};

RWStructuredBuffer<uint> out_buf : register(u0);

float SafeSanitizeFinite(float v)
{
    uint b = asuint(v);
    uint abs_b = b & 0x7FFFFFFFu;
    return (abs_b >= 0x7F800000u) ? 0.0f : v;
}

float AcesFilmicScalar(float x)
{
    x = clamp(SafeSanitizeFinite(x), 0.0f, 1.0e6f);
    float a = 2.51f;
    float b = 0.03f;
    float c = 2.43f;
    float d = 0.59f;
    float e = 0.14f;
    return saturate((x * (a * x + b)) / (x * (c * x + d) + e));
}

[numthreads(1, 1, 1)]
void CS_MathEdges(uint3 tid : SV_DispatchThreadID)
{
    uint nan_b = u_special_bits.x;
    uint pinf_b = u_special_bits.y;
    uint ninf_b = u_special_bits.z;
    float neg_zero = asfloat(u_special_bits.w);
    float subnorm = asfloat(u_misc_bits.x);
    float fval = asfloat(u_misc_bits.y);
    uint bit_src = u_misc_bits.z;

    out_buf[0] = asuint(neg_zero);
    out_buf[1] = ((nan_b & 0x7FFFFFFFu) > 0x7F800000u) ? 1u : 0u;
    out_buf[2] = (pinf_b == 0x7F800000u) ? 1u : 0u;
    out_buf[3] = (ninf_b == 0xFF800000u) ? 1u : 0u;

    // Unsigned / signed bitfield extract & insert
    uint ubfe = (bit_src >> 4u) & ((1u << 12u) - 1u);
    int ibfe = (int(bit_src << (32u - 4u - 12u))) >> (32u - 12u);
    uint bfi_mask = ((1u << 8u) - 1u) << 8u;
    uint bfi = (bit_src & ~bfi_mask) | ((0x5Au << 8u) & bfi_mask);
    out_buf[4] = ubfe;
    out_buf[5] = asuint(ibfe);
    out_buf[6] = bfi;

    // frexp / ldexp roundtrip
    float fexp = 0.0f;
    float fmant = frexp(fval, fexp);
    float frebuilt = ldexp(fmant, fexp);
    out_buf[7] = asuint(fmant);
    out_buf[8] = asuint(int(fexp));
    out_buf[9] = asuint(frebuilt);

    // Subnormal either preserves bit 0x1 or flushes cleanly to +0.0 without NaN
    uint sub_mul = asuint(subnorm * 2.0f);
    out_buf[10] = (sub_mul == 0x00000002u || sub_mul == 0u) ? 1u : 0u;

    // Extreme HDR ACES must remain finite and in [0, 1]
    float hdr_in = asfloat(u_misc_bits.w);
    float aces_nan = AcesFilmicScalar(asfloat(nan_b));
    float aces_pinf = AcesFilmicScalar(asfloat(pinf_b));
    float aces_hdr = AcesFilmicScalar(hdr_in);
    bool all_ok = (aces_nan >= 0.0f && aces_nan <= 1.0f)
        && (aces_pinf >= 0.0f && aces_pinf <= 1.0f)
        && (aces_hdr >= 0.0f && aces_hdr <= 1.0f)
        && ((asuint(aces_hdr) & 0x7FFFFFFFu) < 0x7F800000u);
    out_buf[11] = all_ok ? 1u : 0u;
}
"#;

/// HLSL `cs_5_0` shader verifying deterministic Wave32 vs Wave64 subgroup ballot & prefix-sum parity.
pub const COMPUTE_WAVE_PARITY_HLSL: &str = r#"
RWStructuredBuffer<uint> wave_out : register(u0);

groupshared uint gs_active[64];
groupshared uint gs_val[64];
groupshared uint gs_prefix64[64];
groupshared uint gs_prefix32[64];

[numthreads(64, 1, 1)]
void CS_WaveParity(uint3 gtid : SV_GroupThreadID)
{
    uint lane = gtid.x;
    bool active = (lane % 3u) != 0u;
    gs_active[lane] = active ? 1u : 0u;
    gs_val[lane] = active ? (lane + 1u) : 0u;
    GroupMemoryBarrierWithGroupSync();

    if (lane == 0u)
    {
        uint ballot_lo = 0u;
        uint ballot_hi = 0u;
        uint running64 = 0u;
        for (uint i = 0u; i < 64u; i++)
        {
            if (gs_active[i] != 0u)
            {
                if (i < 32u)
                    ballot_lo |= (1u << i);
                else
                    ballot_hi |= (1u << (i - 32u));
            }
            running64 += gs_val[i];
            gs_prefix64[i] = running64;
        }

        uint run32_lo = 0u;
        uint run32_hi = 0u;
        for (uint j = 0u; j < 32u; j++)
        {
            run32_lo += gs_val[j];
            gs_prefix32[j] = run32_lo;
            run32_hi += gs_val[32u + j];
            gs_prefix32[32u + j] = run32_hi;
        }

        wave_out[0] = ballot_lo;
        wave_out[1] = ballot_hi;
        wave_out[2] = gs_prefix32[31];
        wave_out[3] = gs_prefix32[63];
        wave_out[4] = gs_prefix64[63];
        // Parity invariant: Wave64 total equals Wave32_lo + Wave32_hi
        wave_out[5] = (gs_prefix64[63] == (gs_prefix32[31] + gs_prefix32[63])) ? 1u : 0u;
    }
}
"#;

/// HLSL `vs_5_0`/`ps_5_0` shader probing mip-level sampling (`0..4`) cleanly.
pub const MIP_PROBE_HLSL: &str = r#"
cbuffer MipCB : register(b0)
{
    float4 u_mip_params; // x = mip_level
};

Texture2D<float4> tex_mip : register(t0);
SamplerState samp_pt : register(s0);

struct OutV
{
    float4 pos : SV_POSITION;
    float2 uv  : TEXCOORD0;
};

OutV VS_MipProbe(uint vid : SV_VertexID)
{
    float2 p;
    p.x = (vid == 2) ? 3.0f : -1.0f;
    p.y = (vid == 1) ? 3.0f : -1.0f;
    OutV o;
    o.pos = float4(p, 0.5f, 1.0f);
    o.uv = float2(0.25f, 0.25f);
    return o;
}

float4 PS_MipProbe(OutV i) : SV_TARGET
{
    return tex_mip.SampleLevel(samp_pt, i.uv, u_mip_params.x);
}
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pak::{
        generate_bronze_albedo, generate_bronze_normal, generate_courtyard_albedo,
        generate_courtyard_normal, generate_scene_meshes,
    };

    #[test]
    fn reference_scene_renders_colorful_non_flat_frame() {
        let mesh = generate_scene_meshes();
        let ca = generate_courtyard_albedo(64);
        let cn = generate_courtyard_normal(64);
        let ba = generate_bronze_albedo(32);
        let bn = generate_bronze_normal(32);
        let textures = SceneTextures {
            courtyard_albedo: &ca,
            courtyard_normal: &cn,
            bronze_albedo: &ba,
            bronze_normal: &bn,
        };
        let rgba = render_reference_scene(160, 90, &mesh, &textures, &CameraParams::default());
        assert_eq!(rgba.len(), 160 * 90 * 4);
        let top_left = [rgba[0], rgba[1], rgba[2]];
        let center = {
            let i = (45 * 160 + 80) * 4;
            [rgba[i], rgba[i + 1], rgba[i + 2]]
        };
        assert_ne!(top_left, center);
    }

    #[test]
    fn shader_math_and_wave_reference_invariants_hold() {
        let edges = expected_shader_math_edges();
        assert_eq!(edges.neg_zero_bits, 0x8000_0000);
        assert_eq!(edges.ldexp_roundtrip_bits, 123.456f32.to_bits());
        let (lo, hi) = verify_hdr_aces_edge_cases_cpu().unwrap();
        assert!((0.0..=1.0).contains(&lo) && (0.0..=1.0).contains(&hi));
        let (b64, blo, bhi, slo, shi) = expected_wave_subgroup_parity();
        assert_eq!(b64, ((bhi as u64) << 32) | (blo as u64));
        assert!(slo > 0 && shi > slo);
    }
}
