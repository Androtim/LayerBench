//! Portable Stress-Lab configuration, resolution matrix entries, Auto-DRS controller, and telemetry state.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

/// Supported output resolution presets (`720p`, `1080p`, `1440p`, `4K`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ResolutionPreset {
    #[default]
    Res720p,
    Res1080p,
    Res1440p,
    Res4k,
}

impl ResolutionPreset {
    pub const ALL: [Self; 4] = [Self::Res720p, Self::Res1080p, Self::Res1440p, Self::Res4k];

    pub fn from_str_cli(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "720p" | "1280x720" | "hd" => Ok(Self::Res720p),
            "1080p" | "1920x1080" | "fhd" => Ok(Self::Res1080p),
            "1440p" | "2560x1440" | "qhd" => Ok(Self::Res1440p),
            "4k" | "2160p" | "3840x2160" | "uhd" => Ok(Self::Res4k),
            other => Err(format!(
                "Invalid resolution '{other}'. Expected: 720p, 1080p, 1440p, 4k, or matrix"
            )),
        }
    }

    pub const fn dimensions(self) -> (u32, u32) {
        match self {
            Self::Res720p => (1280, 720),
            Self::Res1080p => (1920, 1080),
            Self::Res1440p => (2560, 1440),
            Self::Res4k => (3840, 2160),
        }
    }

    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Res720p => "720p",
            Self::Res1080p => "1080p",
            Self::Res1440p => "1440p",
            Self::Res4k => "4K",
        }
    }

    pub const fn cli_name(self) -> &'static str {
        match self {
            Self::Res720p => "720p",
            Self::Res1080p => "1080p",
            Self::Res1440p => "1440p",
            Self::Res4k => "4k",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Res720p => "720p (1280x720)",
            Self::Res1080p => "1080p (1920x1080)",
            Self::Res1440p => "1440p (2560x1440)",
            Self::Res4k => "4K (3840x2160)",
        }
    }

    pub fn stepped(self, dir: i32) -> Self {
        let idx = Self::ALL.iter().position(|&r| r == self).unwrap_or(0) as i32;
        let next = (idx + dir).rem_euclid(Self::ALL.len() as i32) as usize;
        Self::ALL[next]
    }
}

/// CLI `--res` target selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResolutionTarget {
    Single(ResolutionPreset),
    Matrix,
}

impl Default for ResolutionTarget {
    fn default() -> Self {
        Self::Single(ResolutionPreset::Res720p)
    }
}

impl ResolutionTarget {
    pub fn from_str_cli(s: &str) -> Result<Self, String> {
        if s.trim().eq_ignore_ascii_case("matrix") {
            Ok(Self::Matrix)
        } else {
            Ok(Self::Single(ResolutionPreset::from_str_cli(s)?))
        }
    }

    pub const fn cli_name(self) -> &'static str {
        match self {
            Self::Single(r) => r.cli_name(),
            Self::Matrix => "matrix",
        }
    }
}

/// Built-in spatial upscaling + contrast-adaptive sharpening mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UpscalerMode {
    #[default]
    Native,
    Quality,
    Balanced,
    Performance,
}

impl UpscalerMode {
    pub const ALL: [Self; 4] = [
        Self::Native,
        Self::Quality,
        Self::Balanced,
        Self::Performance,
    ];

    pub fn from_str_cli(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "native" | "100" | "off" => Ok(Self::Native),
            "quality" | "67" => Ok(Self::Quality),
            "balanced" | "58" => Ok(Self::Balanced),
            "performance" | "perf" | "50" => Ok(Self::Performance),
            other => Err(format!(
                "Invalid upscaler '{other}'. Expected: native, quality, balanced, or performance"
            )),
        }
    }

    pub const fn scale_pct(self) -> u32 {
        match self {
            Self::Native => 100,
            Self::Quality => 67,
            Self::Balanced => 58,
            Self::Performance => 50,
        }
    }

    pub const fn cli_name(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::Quality => "quality",
            Self::Balanced => "balanced",
            Self::Performance => "performance",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Native => "Native (100%)",
            Self::Quality => "EASU+RCAS Quality (67%)",
            Self::Balanced => "EASU+RCAS Balanced (58%)",
            Self::Performance => "EASU+RCAS Perf (50%)",
        }
    }

    pub fn stepped(self, dir: i32) -> Self {
        let idx = Self::ALL.iter().position(|&v| v == self).unwrap_or(0) as i32;
        Self::ALL[(idx + dir).rem_euclid(Self::ALL.len() as i32) as usize]
    }
}

/// Ray tracing mode (hardware capability gated via D3D12 OPTIONS5 RaytracingTier).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RtMode {
    #[default]
    Off,
    Shadows,
    ShadowsAndReflections,
}

impl RtMode {
    pub const ALL: [Self; 3] = [Self::Off, Self::Shadows, Self::ShadowsAndReflections];

    pub fn from_str_cli(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "off" | "0" => Ok(Self::Off),
            "shadows" | "1" => Ok(Self::Shadows),
            "full" | "on" | "reflections" | "2" => Ok(Self::ShadowsAndReflections),
            other => Err(format!(
                "Invalid --rt mode '{other}'. Expected: off, shadows, or full"
            )),
        }
    }

    pub const fn cli_name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Shadows => "shadows",
            Self::ShadowsAndReflections => "full",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "OFF",
            Self::Shadows => "RT Shadows",
            Self::ShadowsAndReflections => "RT Shd+Refl",
        }
    }

    pub const fn code(self) -> u32 {
        match self {
            Self::Off => 0,
            Self::Shadows => 1,
            Self::ShadowsAndReflections => 2,
        }
    }

    pub fn stepped(self, dir: i32) -> Self {
        let idx = Self::ALL.iter().position(|&v| v == self).unwrap_or(0) as i32;
        Self::ALL[(idx + dir).rem_euclid(Self::ALL.len() as i32) as usize]
    }
}

/// Shadow-map / PCF filtering quality.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SoftShadowMode {
    Off,
    Low,
    #[default]
    High,
}

impl SoftShadowMode {
    pub const ALL: [Self; 3] = [Self::Off, Self::Low, Self::High];

    pub fn from_str_cli(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "off" | "0" => Ok(Self::Off),
            "low" | "1" => Ok(Self::Low),
            "high" | "2" | "on" => Ok(Self::High),
            other => Err(format!(
                "Invalid --shadows '{other}'. Expected: off, low, or high"
            )),
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "OFF",
            Self::Low => "Low (1-Tap)",
            Self::High => "High (PCF)",
        }
    }

    pub const fn code(self) -> u32 {
        match self {
            Self::Off => 0,
            Self::Low => 1,
            Self::High => 2,
        }
    }

    pub fn stepped(self, dir: i32) -> Self {
        let idx = Self::ALL.iter().position(|&v| v == self).unwrap_or(2) as i32;
        Self::ALL[(idx + dir).rem_euclid(Self::ALL.len() as i32) as usize]
    }
}

/// Scene geometry multiplier (`1x` / `4x` / `16x` / `64x`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ComplexityLevel {
    #[default]
    X1,
    X4,
    X16,
    X64,
}

impl ComplexityLevel {
    pub const ALL: [Self; 4] = [Self::X1, Self::X4, Self::X16, Self::X64];

    pub fn from_str_cli(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().trim_end_matches('x') {
            "1" => Ok(Self::X1),
            "4" => Ok(Self::X4),
            "16" => Ok(Self::X16),
            "64" => Ok(Self::X64),
            other => Err(format!(
                "Invalid --complexity '{other}'. Expected: 1, 4, 16, or 64"
            )),
        }
    }

    pub const fn multiplier(self) -> u32 {
        match self {
            Self::X1 => 1,
            Self::X4 => 4,
            Self::X16 => 16,
            Self::X64 => 64,
        }
    }

    /// Number of orbiting secondary mesh clusters rendered via instancing.
    pub const fn extra_instances(self) -> u32 {
        match self {
            Self::X1 => 0,
            Self::X4 => 18,
            Self::X16 => 90,
            Self::X64 => 380,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::X1 => "1x (Base)",
            Self::X4 => "4x (18 Clusters)",
            Self::X16 => "16x (90 Clusters)",
            Self::X64 => "64x (380 Clusters)",
        }
    }

    pub fn stepped(self, dir: i32) -> Self {
        let idx = Self::ALL.iter().position(|&v| v == self).unwrap_or(0) as i32;
        Self::ALL[(idx + dir).rem_euclid(Self::ALL.len() as i32) as usize]
    }
}

/// Frame rate limiter preset (`Unlocked`, `30`, `60`, `120`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FpsCapMode {
    #[default]
    Unlocked,
    Fps30,
    Fps60,
    Fps120,
}

impl FpsCapMode {
    pub const ALL: [Self; 4] = [Self::Unlocked, Self::Fps30, Self::Fps60, Self::Fps120];

    pub fn from_str_cli(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "0" | "unlocked" | "off" | "none" => Ok(Self::Unlocked),
            "30" => Ok(Self::Fps30),
            "60" => Ok(Self::Fps60),
            "120" => Ok(Self::Fps120),
            other => Err(format!(
                "Invalid --fps-cap '{other}'. Expected: 0 (unlocked), 30, 60, or 120"
            )),
        }
    }

    pub const fn target_fps(self) -> u32 {
        match self {
            Self::Unlocked => 0,
            Self::Fps30 => 30,
            Self::Fps60 => 60,
            Self::Fps120 => 120,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Unlocked => "Unlocked",
            Self::Fps30 => "30 FPS",
            Self::Fps60 => "60 FPS",
            Self::Fps120 => "120 FPS",
        }
    }

    pub fn stepped(self, dir: i32) -> Self {
        let idx = Self::ALL.iter().position(|&v| v == self).unwrap_or(0) as i32;
        Self::ALL[(idx + dir).rem_euclid(Self::ALL.len() as i32) as usize]
    }
}

pub const LIGHT_PRESETS: [u32; 5] = [2, 8, 16, 32, 64];
pub const VRAM_PRESETS_MB: [u32; 5] = [0, 512, 1024, 2048, 4096];
pub const AUDIO_VOICE_PRESETS: [u32; 4] = [0, 4, 16, 32];

/// Returns valid CPU worker count presets (`1, 4, 6, 8, 16, 2x Host Cores`).
pub fn cpu_worker_presets(logical_cores: u32) -> Vec<u32> {
    let double_cores = (logical_cores.max(1) * 2).clamp(2, 128);
    let mut presets = vec![1, 4, 6, 8, 16];
    if !presets.contains(&double_cores) {
        presets.push(double_cores);
    }
    presets.sort_unstable();
    presets
}

/// Complete live-editable settings state shared between CLI, interactive HUD, and GPU renderer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabSettings {
    pub resolution: ResolutionPreset,
    pub upscaler: UpscalerMode,
    pub auto_drs: bool,
    /// Dynamic resolution percentage adjusted smoothly when `auto_drs == true`.
    pub drs_current_pct: u32,
    pub rcas_sharpness_pct: u32,
    pub rt_mode: RtMode,
    pub soft_shadows: SoftShadowMode,
    pub ssao: bool,
    pub ssr: bool,
    pub volumetric_fog: bool,
    pub taa: bool,
    pub bloom_aces: bool,
    pub complexity: ComplexityLevel,
    pub point_lights: u32,
    pub fps_cap: FpsCapMode,
    pub vram_pressure_mb: u32,
    pub cpu_workers: u32,
    pub audio_voices: u32,
    pub host_logical_cores: u32,
    pub rt_supported: bool,
    pub rt_tier: u32,
}

impl Default for LabSettings {
    fn default() -> Self {
        let cores = std::thread::available_parallelism()
            .map(|n| n.get() as u32)
            .unwrap_or(4);
        Self {
            resolution: ResolutionPreset::Res720p,
            upscaler: UpscalerMode::Native,
            auto_drs: false,
            drs_current_pct: 100,
            rcas_sharpness_pct: 50,
            rt_mode: RtMode::Off,
            soft_shadows: SoftShadowMode::High,
            ssao: false,
            ssr: false,
            volumetric_fog: false,
            taa: false,
            bloom_aces: true,
            complexity: ComplexityLevel::X1,
            point_lights: 2,
            fps_cap: FpsCapMode::Unlocked,
            vram_pressure_mb: 0,
            cpu_workers: 4.min(cores.max(1)),
            audio_voices: 0,
            host_logical_cores: cores,
            rt_supported: false,
            rt_tier: 0,
        }
    }
}

impl LabSettings {
    /// Clean baseline preset matching the deterministic CPU reference render (`SSIM >= 0.995`).
    pub fn baseline_reference(res: ResolutionPreset) -> Self {
        Self {
            resolution: res,
            upscaler: UpscalerMode::Native,
            auto_drs: false,
            drs_current_pct: 100,
            rcas_sharpness_pct: 0,
            rt_mode: RtMode::Off,
            soft_shadows: SoftShadowMode::High,
            ssao: false,
            ssr: false,
            volumetric_fog: false,
            taa: false,
            bloom_aces: true,
            complexity: ComplexityLevel::X1,
            point_lights: 0,
            fps_cap: FpsCapMode::Unlocked,
            vram_pressure_mb: 0,
            cpu_workers: 1,
            audio_voices: 0,
            host_logical_cores: std::thread::available_parallelism()
                .map(|n| n.get() as u32)
                .unwrap_or(4),
            rt_supported: false,
            rt_tier: 0,
        }
    }

    /// Returns whether active settings have any extra post-processing, dynamic lights, or complexity
    /// beyond the deterministic CPU reference scene.
    pub fn is_reference_exact_mode(&self) -> bool {
        self.upscaler == UpscalerMode::Native
            && !self.auto_drs
            && self.rcas_sharpness_pct == 0
            && self.rt_mode == RtMode::Off
            && self.soft_shadows == SoftShadowMode::High
            && !self.ssao
            && !self.ssr
            && !self.volumetric_fog
            && !self.taa
            && self.bloom_aces
            && self.complexity == ComplexityLevel::X1
            && self.point_lights == 0
    }

    /// Returns effective internal render scale (`50..=100`).
    pub fn effective_scale_pct(&self) -> u32 {
        let ceiling = self.upscaler.scale_pct();
        if self.auto_drs {
            self.drs_current_pct.clamp(50, ceiling)
        } else {
            ceiling
        }
    }

    /// Computes internal render dimensions `(render_w, render_h)` clamped cleanly inside output `(out_w, out_h)`.
    pub fn internal_render_dims(&self) -> (u32, u32) {
        let (ow, oh) = self.resolution.dimensions();
        let pct = self.effective_scale_pct();
        if pct >= 100 {
            return (ow, oh);
        }
        let rw = ((ow * pct) / 100).clamp(64, ow) & !1;
        let rh = ((oh * pct) / 100).clamp(64, oh) & !1;
        (rw.max(64), rh.max(64))
    }

    /// Closed-loop Auto-DRS controller adapting render scale smoothly in both directions
    /// based on live GPU/frame-time headroom.
    pub fn update_auto_drs(&mut self, frame_ms: f64) {
        let ceiling = self.upscaler.scale_pct();
        if !self.auto_drs {
            self.drs_current_pct = ceiling;
            return;
        }
        let target_ms = match self.fps_cap {
            FpsCapMode::Fps30 => 33.33,
            FpsCapMode::Fps60 => 16.67,
            FpsCapMode::Fps120 => 8.33,
            FpsCapMode::Unlocked => 16.67,
        };
        if frame_ms > target_ms * 0.92 {
            self.drs_current_pct = self.drs_current_pct.saturating_sub(2).max(50);
        } else if frame_ms < target_ms * 0.70 {
            self.drs_current_pct = (self.drs_current_pct + 1).min(ceiling);
        }
        self.drs_current_pct = self.drs_current_pct.clamp(50, ceiling);
    }

    /// Clamps every field safely into valid bounds (preserving hardware RT gating).
    pub fn sanitize(&mut self) {
        self.rcas_sharpness_pct = self.rcas_sharpness_pct.min(100);
        self.point_lights = self.point_lights.min(64);
        self.vram_pressure_mb = self.vram_pressure_mb.min(4096);
        self.cpu_workers = self
            .cpu_workers
            .clamp(1, (self.host_logical_cores.max(1) * 2).max(16));
        self.audio_voices = self.audio_voices.min(32);
        if !self.rt_supported {
            self.rt_mode = RtMode::Off;
        }
        let ceil = self.upscaler.scale_pct();
        self.drs_current_pct = self.drs_current_pct.clamp(50, ceil);
    }
}

/// Interactive setting row IDs (matching the 17 Stress-Lab items + 3 live burst actions + vendor plugin row).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HudItem {
    Resolution = 0,
    Upscaler = 1,
    AutoDrs = 2,
    RcasSharpness = 3,
    RayTracing = 4,
    SoftShadows = 5,
    Ssao = 6,
    Ssr = 7,
    VolumetricFog = 8,
    Taa = 9,
    BloomAces = 10,
    Complexity = 11,
    PointLights = 12,
    FpsCap = 13,
    VramPressure = 14,
    CpuWorkers = 15,
    AudioVoices = 16,
    BurstVeh = 17,
    BurstIocp = 18,
    BurstResize = 19,
    VendorPlugins = 20,
}

impl HudItem {
    pub const COUNT: usize = 21;
    pub const ALL: [Self; Self::COUNT] = [
        Self::Resolution,
        Self::Upscaler,
        Self::AutoDrs,
        Self::RcasSharpness,
        Self::RayTracing,
        Self::SoftShadows,
        Self::Ssao,
        Self::Ssr,
        Self::VolumetricFog,
        Self::Taa,
        Self::BloomAces,
        Self::Complexity,
        Self::PointLights,
        Self::FpsCap,
        Self::VramPressure,
        Self::CpuWorkers,
        Self::AudioVoices,
        Self::BurstVeh,
        Self::BurstIocp,
        Self::BurstResize,
        Self::VendorPlugins,
    ];

    pub fn from_index(idx: usize) -> Self {
        Self::ALL[idx.min(Self::COUNT - 1)]
    }

    pub const fn is_editable(self) -> bool {
        !matches!(self, Self::VendorPlugins)
    }

    pub const fn is_action_button(self) -> bool {
        matches!(self, Self::BurstVeh | Self::BurstIocp | Self::BurstResize)
    }

    pub const fn title(self) -> &'static str {
        match self {
            Self::Resolution => "Resolution",
            Self::Upscaler => "Upscaler",
            Self::AutoDrs => "Auto-DRS",
            Self::RcasSharpness => "RCAS Sharpness",
            Self::RayTracing => "Ray Tracing (RT)",
            Self::SoftShadows => "Soft Shadows",
            Self::Ssao => "Ambient Occl (SSAO)",
            Self::Ssr => "Reflections (SSR)",
            Self::VolumetricFog => "Volumetric Fog",
            Self::Taa => "Temporal AA (TAA)",
            Self::BloomAces => "HDR Bloom + ACES",
            Self::Complexity => "Scene Complexity",
            Self::PointLights => "Point Lights",
            Self::FpsCap => "FPS Cap",
            Self::VramPressure => "VRAM Pressure",
            Self::CpuWorkers => "CPU Stress Workers",
            Self::AudioVoices => "48kHz Audio Voices",
            Self::BurstVeh => "[Fire VEH/PAGE_GUARD Burst]",
            Self::BurstIocp => "[Fire 64-Op IOCP VFS Burst]",
            Self::BurstResize => "[Fire 0x0 Resize Recovery]",
            Self::VendorPlugins => "DLSS / FSR 3 / XeSS / Frame Gen",
        }
    }
}

/// Action requested when activating or stepping a HUD row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HudAction {
    None,
    SettingChanged,
    FireVehBurst,
    FireIocpBurst,
    FireResizeBurst,
}

impl LabSettings {
    /// Applies a directional step (`dir = -1 | +1`) or activation (`dir = +1`) on a HUD row.
    pub fn apply_hud_step(&mut self, item: HudItem, dir: i32) -> HudAction {
        let step = if dir < 0 { -1 } else { 1 };
        match item {
            HudItem::Resolution => {
                self.resolution = self.resolution.stepped(step);
                HudAction::SettingChanged
            }
            HudItem::Upscaler => {
                self.upscaler = self.upscaler.stepped(step);
                self.drs_current_pct = self.upscaler.scale_pct();
                HudAction::SettingChanged
            }
            HudItem::AutoDrs => {
                self.auto_drs = !self.auto_drs;
                self.drs_current_pct = self.upscaler.scale_pct();
                HudAction::SettingChanged
            }
            HudItem::RcasSharpness => {
                let next = (self.rcas_sharpness_pct as i32 + step * 10).clamp(0, 100) as u32;
                self.rcas_sharpness_pct = next;
                HudAction::SettingChanged
            }
            HudItem::RayTracing => {
                if self.rt_supported {
                    self.rt_mode = self.rt_mode.stepped(step);
                    HudAction::SettingChanged
                } else {
                    self.rt_mode = RtMode::Off;
                    HudAction::None
                }
            }
            HudItem::SoftShadows => {
                self.soft_shadows = self.soft_shadows.stepped(step);
                HudAction::SettingChanged
            }
            HudItem::Ssao => {
                self.ssao = !self.ssao;
                HudAction::SettingChanged
            }
            HudItem::Ssr => {
                self.ssr = !self.ssr;
                HudAction::SettingChanged
            }
            HudItem::VolumetricFog => {
                self.volumetric_fog = !self.volumetric_fog;
                HudAction::SettingChanged
            }
            HudItem::Taa => {
                self.taa = !self.taa;
                HudAction::SettingChanged
            }
            HudItem::BloomAces => {
                self.bloom_aces = !self.bloom_aces;
                HudAction::SettingChanged
            }
            HudItem::Complexity => {
                self.complexity = self.complexity.stepped(step);
                HudAction::SettingChanged
            }
            HudItem::PointLights => {
                self.point_lights = cycle_u32(&LIGHT_PRESETS, self.point_lights, step);
                HudAction::SettingChanged
            }
            HudItem::FpsCap => {
                self.fps_cap = self.fps_cap.stepped(step);
                HudAction::SettingChanged
            }
            HudItem::VramPressure => {
                self.vram_pressure_mb = cycle_u32(&VRAM_PRESETS_MB, self.vram_pressure_mb, step);
                HudAction::SettingChanged
            }
            HudItem::CpuWorkers => {
                let presets = cpu_worker_presets(self.host_logical_cores);
                self.cpu_workers = cycle_u32(&presets, self.cpu_workers, step);
                HudAction::SettingChanged
            }
            HudItem::AudioVoices => {
                self.audio_voices = cycle_u32(&AUDIO_VOICE_PRESETS, self.audio_voices, step);
                HudAction::SettingChanged
            }
            HudItem::BurstVeh => HudAction::FireVehBurst,
            HudItem::BurstIocp => HudAction::FireIocpBurst,
            HudItem::BurstResize => HudAction::FireResizeBurst,
            HudItem::VendorPlugins => HudAction::None,
        }
    }

    /// Formats the live value string for a HUD row.
    pub fn format_item_value(&self, item: HudItem, burst_status: &BurstStatusSnapshot) -> String {
        match item {
            HudItem::Resolution => self.resolution.label().to_string(),
            HudItem::Upscaler => {
                if self.auto_drs {
                    format!(
                        "{} (DRS {}%)",
                        self.upscaler.cli_name(),
                        self.effective_scale_pct()
                    )
                } else {
                    self.upscaler.label().to_string()
                }
            }
            HudItem::AutoDrs => {
                if self.auto_drs {
                    format!("ON ({}%)", self.effective_scale_pct())
                } else {
                    "OFF".to_string()
                }
            }
            HudItem::RcasSharpness => format!("{}%", self.rcas_sharpness_pct),
            HudItem::RayTracing => {
                if self.rt_supported {
                    self.rt_mode.label().to_string()
                } else {
                    "Unavailable".to_string()
                }
            }
            HudItem::SoftShadows => self.soft_shadows.label().to_string(),
            HudItem::Ssao => on_off(self.ssao).to_string(),
            HudItem::Ssr => on_off(self.ssr).to_string(),
            HudItem::VolumetricFog => on_off(self.volumetric_fog).to_string(),
            HudItem::Taa => on_off(self.taa).to_string(),
            HudItem::BloomAces => on_off(self.bloom_aces).to_string(),
            HudItem::Complexity => self.complexity.label().to_string(),
            HudItem::PointLights => format!("{} Lights", self.point_lights),
            HudItem::FpsCap => self.fps_cap.label().to_string(),
            HudItem::VramPressure => format!("+{} MiB", self.vram_pressure_mb),
            HudItem::CpuWorkers => {
                let double_cores = self.host_logical_cores.max(1) * 2;
                if self.cpu_workers == double_cores {
                    format!("{double_cores} (2x Cores)")
                } else {
                    format!("{} Workers", self.cpu_workers)
                }
            }
            HudItem::AudioVoices => {
                if self.audio_voices == 0 {
                    "0 (Muted)".to_string()
                } else {
                    format!("{} Voices", self.audio_voices)
                }
            }
            HudItem::BurstVeh => burst_status.veh.clone(),
            HudItem::BurstIocp => burst_status.iocp.clone(),
            HudItem::BurstResize => burst_status.resize.clone(),
            HudItem::VendorPlugins => "Coming Soon (Optional Vendor Plugin)".to_string(),
        }
    }
}

fn on_off(b: bool) -> &'static str {
    if b { "ON" } else { "OFF" }
}

fn cycle_u32(slice: &[u32], cur: u32, dir: i32) -> u32 {
    if slice.is_empty() {
        return cur;
    }
    let idx = slice.iter().position(|&v| v == cur).unwrap_or_else(|| {
        slice
            .iter()
            .enumerate()
            .min_by_key(|&(_, &v)| v.abs_diff(cur))
            .map_or(0, |(i, _)| i)
    }) as i32;
    slice[(idx + dir).rem_euclid(slice.len() as i32) as usize]
}

/// Live status strings shown beside the three edge-case burst buttons.
#[derive(Clone, Debug)]
pub struct BurstStatusSnapshot {
    pub veh: String,
    pub iocp: String,
    pub resize: String,
}

impl Default for BurstStatusSnapshot {
    fn default() -> Self {
        Self {
            veh: "Ready".to_string(),
            iocp: "Ready".to_string(),
            resize: "Ready".to_string(),
        }
    }
}

pub const SPARKLINE_LEN: usize = 64;

/// Live telemetry metrics displayed in the HUD corner widget and JSON capture.
#[derive(Clone, Debug)]
pub struct TelemetrySnapshot {
    pub fps: f64,
    pub one_pct_low_fps: f64,
    pub point_one_pct_low_fps: f64,
    pub gpu_ms: f64,
    pub frame_ms: f64,
    pub vram_used_mb: f64,
    pub vram_budget_mb: f64,
    pub gpu_name: String,
    pub backend_tag: String,
    pub paused: bool,
    pub frametime_history_ms: Vec<f32>,
    pub bursts: BurstStatusSnapshot,
}

impl Default for TelemetrySnapshot {
    fn default() -> Self {
        Self {
            fps: 60.0,
            one_pct_low_fps: 58.0,
            point_one_pct_low_fps: 55.0,
            gpu_ms: 4.5,
            frame_ms: 16.67,
            vram_used_mb: 128.0,
            vram_budget_mb: 7181.0,
            gpu_name: "D3D12 Hardware Adapter".to_string(),
            backend_tag: "D3D12".to_string(),
            paused: false,
            frametime_history_ms: vec![16.6; SPARKLINE_LEN],
            bursts: BurstStatusSnapshot::default(),
        }
    }
}

impl TelemetrySnapshot {
    pub fn push_frametime(&mut self, ms: f32) {
        if self.frametime_history_ms.len() >= SPARKLINE_LEN {
            let drain = self.frametime_history_ms.len() + 1 - SPARKLINE_LEN;
            self.frametime_history_ms.drain(0..drain);
        }
        self.frametime_history_ms.push(ms.clamp(0.05, 100.0));
    }
}

/// Computes `(avg_fps, 1%_low_fps, 0.1%_low_fps)` from a sample window of frame times in milliseconds.
pub fn compute_fps_percentiles(frame_ms: &[f64]) -> (f64, f64, f64) {
    if frame_ms.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    let sum: f64 = frame_ms.iter().sum();
    let mean = (sum / frame_ms.len() as f64).max(0.01);
    let mut sorted = frame_ms.to_vec();
    sorted.sort_by(|a, b| b.total_cmp(a));
    let n1 = (sorted.len() / 100).max(1);
    let n01 = (sorted.len() / 1000).max(1);
    let avg_1 = (sorted[..n1].iter().sum::<f64>() / n1 as f64).max(0.01);
    let avg_01 = (sorted[..n01].iter().sum::<f64>() / n01 as f64).max(0.01);
    (1000.0 / mean, 1000.0 / avg_1, 1000.0 / avg_01)
}

/// Single resolution / RT entry recorded by `--res matrix`.
#[derive(Clone, Debug)]
pub struct ResolutionMatrixEntry {
    pub preset: &'static str,
    pub resolution: String,
    pub width: u32,
    pub height: u32,
    pub rt_mode: &'static str,
    pub upscaler: &'static str,
    pub avg_fps: f64,
    pub one_percent_low_fps: f64,
    pub point_one_percent_low_fps: f64,
    pub gpu_ms: f64,
    pub vram_used_mb: f64,
    pub vram_budget_mb: f64,
    pub ssim: f64,
}

/// Live dynamically-resizable CPU stress worker pool used by interactive Stress-Lab mode.
pub struct LiveCpuWorkerPool {
    shared: Arc<PoolShared>,
    workers: Vec<JoinHandle<()>>,
}

struct PoolShared {
    lock: Mutex<bool>,
    cv: Condvar,
    target_count: AtomicUsize,
    work_ticks: AtomicUsize,
}

impl LiveCpuWorkerPool {
    pub fn new(initial_workers: usize) -> Self {
        let shared = Arc::new(PoolShared {
            lock: Mutex::new(false),
            cv: Condvar::new(),
            target_count: AtomicUsize::new(0),
            work_ticks: AtomicUsize::new(0),
        });
        let mut pool = Self {
            shared,
            workers: Vec::new(),
        };
        pool.set_worker_count(initial_workers);
        pool
    }

    pub fn set_worker_count(&mut self, count: usize) {
        let capped = count.clamp(1, 128);
        self.shared.target_count.store(capped, Ordering::SeqCst);
        self.shared.cv.notify_all();

        while self.workers.len() < capped {
            let idx = self.workers.len();
            let s = Arc::clone(&self.shared);
            let handle = thread::spawn(move || {
                let mut acc = (idx as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x517c_c1b7;
                loop {
                    {
                        let stop = s.lock.lock().unwrap();
                        if *stop || idx >= s.target_count.load(Ordering::Acquire) {
                            break;
                        }
                    }
                    // Deterministic synchronization + lightweight integer work
                    for _ in 0..512 {
                        acc = acc
                            .wrapping_mul(6364136223846793005)
                            .wrapping_add(1442695040888963407);
                    }
                    s.work_ticks
                        .fetch_add((acc & 1) as usize, Ordering::Relaxed);
                    thread::sleep(std::time::Duration::from_millis(2));
                }
            });
            self.workers.push(handle);
        }

        while self.workers.len() > capped {
            if let Some(h) = self.workers.pop() {
                let _ = h.join();
            }
        }
    }

    pub fn active_count(&self) -> usize {
        self.workers.len()
    }

    pub fn total_work_ticks(&self) -> usize {
        self.shared.work_ticks.load(Ordering::Relaxed)
    }
}

impl Drop for LiveCpuWorkerPool {
    fn drop(&mut self) {
        {
            let mut stop = self.shared.lock.lock().unwrap();
            *stop = true;
            self.shared.target_count.store(0, Ordering::SeqCst);
            self.shared.cv.notify_all();
        }
        while let Some(h) = self.workers.pop() {
            let _ = h.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolution_presets_and_matrix_parse_cleanly() {
        assert_eq!(
            ResolutionTarget::from_str_cli("720p").unwrap(),
            ResolutionTarget::Single(ResolutionPreset::Res720p)
        );
        assert_eq!(
            ResolutionTarget::from_str_cli("1080p").unwrap(),
            ResolutionTarget::Single(ResolutionPreset::Res1080p)
        );
        assert_eq!(
            ResolutionTarget::from_str_cli("1440p").unwrap(),
            ResolutionTarget::Single(ResolutionPreset::Res1440p)
        );
        assert_eq!(
            ResolutionTarget::from_str_cli("4K").unwrap(),
            ResolutionTarget::Single(ResolutionPreset::Res4k)
        );
        assert_eq!(
            ResolutionTarget::from_str_cli("matrix").unwrap(),
            ResolutionTarget::Matrix
        );
        assert_eq!(ResolutionPreset::Res4k.dimensions(), (3840, 2160));
    }

    #[test]
    fn auto_drs_adapts_smoothly_in_both_directions() {
        let mut s = LabSettings {
            upscaler: UpscalerMode::Native,
            auto_drs: true,
            fps_cap: FpsCapMode::Fps60,
            drs_current_pct: 100,
            ..Default::default()
        };

        for _ in 0..10 {
            s.update_auto_drs(20.0);
        }
        assert!(s.effective_scale_pct() < 100);
        let low = s.effective_scale_pct();
        for _ in 0..25 {
            s.update_auto_drs(6.0);
        }
        assert!(s.effective_scale_pct() > low);
        assert_eq!(s.effective_scale_pct(), 100);
    }

    #[test]
    fn live_settings_mutation_respects_rt_gate_and_cycles_all_items() {
        let mut s = LabSettings {
            rt_supported: false,
            ..Default::default()
        };
        assert_eq!(s.apply_hud_step(HudItem::RayTracing, 1), HudAction::None);
        assert_eq!(s.rt_mode, RtMode::Off);

        s.rt_supported = true;
        assert_eq!(
            s.apply_hud_step(HudItem::RayTracing, 1),
            HudAction::SettingChanged
        );
        assert_eq!(s.rt_mode, RtMode::Shadows);

        for idx in 0..HudItem::COUNT {
            let item = HudItem::from_index(idx);
            let _ = s.apply_hud_step(item, 1);
            let text = s.format_item_value(item, &BurstStatusSnapshot::default());
            assert!(!text.is_empty());
        }
        s.sanitize();
        assert!(s.rcas_sharpness_pct <= 100);
    }

    #[test]
    fn worker_pool_resizes_up_and_down_cleanly() {
        let mut pool = LiveCpuWorkerPool::new(2);
        assert_eq!(pool.active_count(), 2);
        pool.set_worker_count(6);
        assert_eq!(pool.active_count(), 6);
        std::thread::sleep(std::time::Duration::from_millis(12));
        pool.set_worker_count(1);
        assert_eq!(pool.active_count(), 1);
    }
}
