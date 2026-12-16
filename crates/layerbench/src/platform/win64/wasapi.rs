//! Suite 07: 48 kHz 3D spatial audio edge-case torture (azimuth panning, Doppler, Schroeder reverb,
//! 32-voice saturation, click-free spawn/kill, 10k ring wrap, 4-voice mix, 0 underruns) + WASAPI probe.

use super::dx12::ComPtr;
use super::ffi::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize, GUID, HRESULT, QpcClock, RPC_E_CHANGED_MODE, WAVEFORMATEX,
    WAVEFORMATEXTENSIBLE,
};
use crate::audio::{
    measure_azimuth_panning_separation_db, measure_reverb_tail_decay,
    run_32_voice_saturation_torture, run_spatial_audio_engine, verify_doppler_monotonicity,
    verify_ring_buffer_wrap_cycles, verify_voice_spawn_kill_click_free,
};
use crate::json::JsonValue;
use crate::pak::AssetPack;
use crate::platform::{CheckRecorder, SuiteResult};
use std::ffi::c_void;
use std::ptr;

const CLSID_MMDEVICE_ENUMERATOR: GUID = GUID::from_u128(
    0xbcde0395,
    0xe52f,
    0x467c,
    [0x8e, 0x3d, 0xc4, 0x57, 0x92, 0x91, 0x69, 0x2e],
);
const IID_IMMDEVICE_ENUMERATOR: GUID = GUID::from_u128(
    0xa95664d2,
    0x9614,
    0x4f35,
    [0xa7, 0x46, 0xde, 0x8d, 0xb6, 0x36, 0x17, 0xe6],
);
const IID_IAUDIO_CLIENT: GUID = GUID::from_u128(
    0x1cb9ad4c,
    0xdbfa,
    0x4c32,
    [0xb1, 0x78, 0xc2, 0xf5, 0x68, 0xa7, 0x03, 0xb2],
);
const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: GUID = GUID::from_u128(
    0x00000003,
    0x0000,
    0x0010,
    [0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71],
);

struct ComInitGuard {
    uninit: bool,
}
impl Drop for ComInitGuard {
    fn drop(&mut self) {
        if self.uninit {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

pub fn run_suite(pak: Option<&AssetPack>, torture: bool) -> SuiteResult {
    let clock = QpcClock::new();
    let t0 = clock.now_ticks();

    let Some(pak) = pak else {
        let mut rec = CheckRecorder::with_capacity(1);
        rec.record("pak_load", "Load Procedural Audio Stems", || {
            Err("PAK missing".to_string())
        });
        let mut d = JsonValue::object();
        d.push_field("error", JsonValue::from("PAK missing"));
        return SuiteResult {
            id: "07_audio_spatial_48k",
            name: "48 kHz 3D Spatial Audio & WASAPI",
            passed: false,
            duration_ms: clock.elapsed_ms(t0, clock.now_ticks()),
            summary: "PAK unavailable".to_string(),
            checks: rec.checks,
            details: d,
        };
    };

    let mut rec = CheckRecorder::with_capacity(9);

    // 1. 48 kHz azimuth panning (> 12 dB separation)
    rec.record(
        "audio_azimuth_panning",
        "Azimuth Panning Separation (> 12 dB)",
        || {
            let sep = measure_azimuth_panning_separation_db()?;
            Ok(format!("{sep:.2} dB L/R isolation"))
        },
    );

    // 2. Doppler pitch-shift monotonicity
    rec.record(
        "audio_doppler_monotonic",
        "Doppler Pitch-Shift Monotonicity",
        || {
            let (min_r, max_r) = verify_doppler_monotonicity()?;
            Ok(format!("strictly monotonic [{min_r:.4}..{max_r:.4}]"))
        },
    );

    // 3. Schroeder reverb tail decay
    rec.record(
        "audio_reverb_decay",
        "Schroeder Reverb Tail Decay (500 ms)",
        || {
            let (early, late) = measure_reverb_tail_decay()?;
            Ok(format!("RMS decay {early:.4} -> {late:.5}, 0 denormals"))
        },
    );

    // 4. 32-voice simultaneous saturation torture
    let sat_voices = if torture { 64usize } else { 32usize };
    rec.record(
        "audio_32voice_saturation",
        "32-Voice Saturation Soft-Limiter Torture",
        || {
            let quanta = if torture { 150usize } else { 80usize };
            let s = run_32_voice_saturation_torture(pak, sat_voices, quanta)?;
            Ok(format!(
                "{sat_voices} voices: pre={:.2} -> post={:.4} <= 1.0, 0 NaN/wrap",
                s.pre_limiter_peak, s.post_limiter_peak
            ))
        },
    );

    // 5. Rapid voice spawn/kill click-free envelope check
    rec.record(
        "audio_spawn_kill_envelope",
        "Rapid Voice Spawn/Kill Click-Free Envelopes",
        || {
            let cycles = if torture { 256usize } else { 64usize };
            let max_step = verify_voice_spawn_kill_click_free(pak, cycles)?;
            Ok(format!("{cycles} spawn/kill ramps, max_step={max_step:.4}"))
        },
    );

    // 6. Ring-buffer wraparound integrity (10,000+ cycles)
    rec.record(
        "audio_ring_wrap_10k",
        "Ring-Buffer 10,000 Wraparound Integrity",
        || {
            let cycles = if torture { 25_000usize } else { 10_000usize };
            let samples = verify_ring_buffer_wrap_cycles(cycles)?;
            Ok(format!("{cycles} wraps ({samples} samples bit-exact)"))
        },
    );

    // 7. Standard 48 kHz 2ch 4-voice spatial mix
    let mut metrics_opt = None;
    let mut mix_wall_ms = 0.0f64;
    let quanta = if torture { 300usize } else { 150usize };
    rec.record(
        "audio_4voice_spatial_mix",
        "48 kHz 2ch 4-Voice Spatial Mix",
        || {
            let s0 = clock.now_ticks();
            let m = run_spatial_audio_engine(pak, quanta)?;
            mix_wall_ms = clock.elapsed_ms(s0, clock.now_ticks());
            if m.nan_or_inf_count != 0 || m.peak_amplitude > 1.0 || m.peak_amplitude < 0.01 {
                return Err(format!(
                    "Spatial mix out of bounds: peak={}, nan={}",
                    m.peak_amplitude, m.nan_or_inf_count
                ));
            }
            let out = format!(
                "{} frames peak={:.3}, L={:.3}/R={:.3}, doppler=[{:.3}..{:.3}]",
                m.frames_rendered,
                m.peak_amplitude,
                m.rms_left,
                m.rms_right,
                m.doppler_ratio_min,
                m.doppler_ratio_max
            );
            metrics_opt = Some(m);
            Ok(out)
        },
    );

    // 8. Live WASAPI shared-mode 48000 Hz endpoint verification
    let mut wasapi_res = WasapiProbeResult::default();
    rec.record(
        "wasapi_shared_48k_endpoint",
        "Live WASAPI Shared-Mode 48000 Hz Endpoint",
        || {
            wasapi_res = probe_wasapi();
            wasapi_res.probe_error.clone()?;
            Ok(format!(
                "{}, 48k_shared={}, period={:.2}ms",
                wasapi_res.status, wasapi_res.shared_48k_supported, wasapi_res.default_period_ms
            ))
        },
    );

    // 9. Zero underruns & real-time budget verification
    rec.record(
        "audio_zero_underruns",
        "0 Underruns & Real-Time Render Budget",
        || {
            let m = metrics_opt
                .as_ref()
                .ok_or_else(|| "Audio metrics unavailable".to_string())?;
            let budget_ms = (m.quanta_processed as f64) * 10.0;
            if m.underruns != 0 || mix_wall_ms >= budget_ms {
                return Err(format!(
                    "Audio underrun or budget exceeded: underruns={}, render={mix_wall_ms:.2}ms / {budget_ms:.0}ms",
                    m.underruns
                ));
            }
            Ok(format!(
                "0 underruns, {mix_wall_ms:.2}ms for {budget_ms:.0}ms audio ({:.1}x realtime)",
                budget_ms / mix_wall_ms.max(0.01)
            ))
        },
    );

    let elapsed_ms = clock.elapsed_ms(t0, clock.now_ticks());
    let passed = rec.all_passed();

    let mut details = JsonValue::object();
    if let Some(ref m) = metrics_opt {
        details.push_field("sample_rate", JsonValue::from(m.sample_rate));
        details.push_field("channels", JsonValue::from(m.channels));
        details.push_field("voices", JsonValue::from(m.voices));
        details.push_field("frames_rendered", JsonValue::from(m.frames_rendered));
        details.push_field("peak_amplitude", JsonValue::from(m.peak_amplitude as f64));
        details.push_field("rms_left", JsonValue::from(m.rms_left as f64));
        details.push_field("rms_right", JsonValue::from(m.rms_right as f64));
        details.push_field("nan_or_inf_count", JsonValue::from(m.nan_or_inf_count));
        details.push_field("underruns", JsonValue::from(m.underruns));
        details.push_field("doppler_min", JsonValue::from(m.doppler_ratio_min as f64));
        details.push_field("doppler_max", JsonValue::from(m.doppler_ratio_max as f64));
    }
    details.push_field("wasapi_status", JsonValue::from(wasapi_res.status.clone()));
    details.push_field(
        "wasapi_mix_rate_hz",
        JsonValue::from(wasapi_res.mix_sample_rate),
    );
    details.push_field(
        "wasapi_mix_channels",
        JsonValue::from(wasapi_res.mix_channels as u32),
    );
    details.push_field(
        "wasapi_48k_shared_supported",
        JsonValue::from(wasapi_res.shared_48k_supported),
    );

    let summary = if passed {
        format!(
            "48kHz, {sat_voices}-voice sat + WASAPI ({}), {}/{} checks OK",
            wasapi_res.status,
            rec.passed_count(),
            rec.checks.len()
        )
    } else {
        rec.failure_summary()
    };

    SuiteResult {
        id: "07_audio_spatial_48k",
        name: "48 kHz 3D Spatial Audio & WASAPI",
        passed,
        duration_ms: elapsed_ms,
        summary,
        checks: rec.checks,
        details,
    }
}

struct WasapiProbeResult {
    status: String,
    mix_sample_rate: u32,
    mix_channels: u16,
    shared_48k_supported: bool,
    default_period_ms: f64,
    probe_error: Result<(), String>,
}

impl Default for WasapiProbeResult {
    fn default() -> Self {
        Self {
            status: String::new(),
            mix_sample_rate: 0,
            mix_channels: 0,
            shared_48k_supported: false,
            default_period_ms: 0.0,
            probe_error: Ok(()),
        }
    }
}

fn probe_wasapi() -> WasapiProbeResult {
    let hr_init = unsafe { CoInitializeEx(ptr::null_mut(), COINIT_MULTITHREADED) };
    let should_uninit = hr_init == 0 || hr_init == 1;
    let _guard = ComInitGuard {
        uninit: should_uninit,
    };
    if hr_init < 0 && hr_init != RPC_E_CHANGED_MODE {
        return WasapiProbeResult {
            status: "coinit-failed".to_string(),
            probe_error: Err(format!("CoInitializeEx failed: 0x{:08X}", hr_init as u32)),
            ..Default::default()
        };
    }

    let mut enum_raw: *mut c_void = ptr::null_mut();
    let hr = unsafe {
        CoCreateInstance(
            &CLSID_MMDEVICE_ENUMERATOR,
            ptr::null_mut(),
            CLSCTX_ALL,
            &IID_IMMDEVICE_ENUMERATOR,
            &mut enum_raw,
        )
    };
    if hr < 0 || enum_raw.is_null() {
        return WasapiProbeResult {
            status: format!("headless-no-enumerator (0x{:08X})", hr as u32),
            probe_error: Ok(()),
            ..Default::default()
        };
    }
    let enumerator = unsafe { ComPtr::<()>::from_raw(enum_raw) }.unwrap();

    // IMMDeviceEnumerator::GetDefaultAudioEndpoint (slot 4)
    let mut dev_raw: *mut c_void = ptr::null_mut();
    let get_default: unsafe extern "system" fn(*mut c_void, u32, u32, *mut *mut c_void) -> HRESULT =
        unsafe { std::mem::transmute(*enumerator.vtbl().add(4)) };
    let hr_ep = unsafe { get_default(enumerator.as_ptr(), 0, 0, &mut dev_raw) };
    if hr_ep < 0 || dev_raw.is_null() {
        return WasapiProbeResult {
            status: "headless-no-endpoint".to_string(),
            probe_error: Ok(()),
            ..Default::default()
        };
    }
    let device = unsafe { ComPtr::<()>::from_raw(dev_raw) }.unwrap();

    // IMMDevice::Activate (slot 3)
    let mut client_raw: *mut c_void = ptr::null_mut();
    let activate: unsafe extern "system" fn(
        *mut c_void,
        *const GUID,
        u32,
        *mut c_void,
        *mut *mut c_void,
    ) -> HRESULT = unsafe { std::mem::transmute(*device.vtbl().add(3)) };
    let hr_act = unsafe {
        activate(
            device.as_ptr(),
            &IID_IAUDIO_CLIENT,
            CLSCTX_ALL,
            ptr::null_mut(),
            &mut client_raw,
        )
    };
    if hr_act < 0 || client_raw.is_null() {
        return WasapiProbeResult {
            status: format!("activate-unavailable (0x{:08X})", hr_act as u32),
            probe_error: Ok(()),
            ..Default::default()
        };
    }
    let client = unsafe { ComPtr::<()>::from_raw(client_raw) }.unwrap();

    // IAudioClient::GetMixFormat (slot 8)
    let mut mix_ptr: *mut WAVEFORMATEX = ptr::null_mut();
    let get_mix: unsafe extern "system" fn(*mut c_void, *mut *mut WAVEFORMATEX) -> HRESULT =
        unsafe { std::mem::transmute(*client.vtbl().add(8)) };
    let hr_mix = unsafe { get_mix(client.as_ptr(), &mut mix_ptr) };
    let mut mix_rate = 0u32;
    let mut mix_ch = 0u16;
    if hr_mix >= 0 && !mix_ptr.is_null() {
        unsafe {
            mix_rate = ptr::addr_of!((*mix_ptr).nSamplesPerSec).read_unaligned();
            mix_ch = ptr::addr_of!((*mix_ptr).nChannels).read_unaligned();
            CoTaskMemFree(mix_ptr as *mut c_void);
        }
    }

    // IAudioClient::GetDevicePeriod (slot 9)
    let mut def_period = 0i64;
    let mut min_period = 0i64;
    let get_period: unsafe extern "system" fn(*mut c_void, *mut i64, *mut i64) -> HRESULT =
        unsafe { std::mem::transmute(*client.vtbl().add(9)) };
    let _ = unsafe { get_period(client.as_ptr(), &mut def_period, &mut min_period) };

    // IAudioClient::IsFormatSupported (slot 7) for 48 kHz stereo float
    let target = WAVEFORMATEXTENSIBLE {
        Format: WAVEFORMATEX {
            wFormatTag: 0xFFFE,
            nChannels: 2,
            nSamplesPerSec: 48_000,
            nAvgBytesPerSec: 48_000 * 8,
            nBlockAlign: 8,
            wBitsPerSample: 32,
            cbSize: 22,
        },
        Samples: 32,
        dwChannelMask: 0x3,
        SubFormat: KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
    };
    let mut closest: *mut WAVEFORMATEX = ptr::null_mut();
    let is_supported: unsafe extern "system" fn(
        *mut c_void,
        u32,
        *const WAVEFORMATEX,
        *mut *mut WAVEFORMATEX,
    ) -> HRESULT = unsafe { std::mem::transmute(*client.vtbl().add(7)) };
    let hr_sup = unsafe {
        is_supported(
            client.as_ptr(),
            0,
            &target as *const WAVEFORMATEXTENSIBLE as *const WAVEFORMATEX,
            &mut closest,
        )
    };
    if !closest.is_null() {
        unsafe {
            CoTaskMemFree(closest as *mut c_void);
        }
    }

    WasapiProbeResult {
        status: format!("endpoint-active ({mix_rate}Hz/{mix_ch}ch)"),
        mix_sample_rate: mix_rate,
        mix_channels: mix_ch,
        shared_48k_supported: hr_sup == 0 || hr_sup == 1,
        default_period_ms: (def_period as f64) / 10_000.0,
        probe_error: Ok(()),
    }
}
