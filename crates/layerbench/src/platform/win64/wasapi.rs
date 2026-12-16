//! Suite 07: 48 kHz 4-voice 3D spatialized audio engine + headless-safe WASAPI shared-mode probe.

use super::dx12::ComPtr;
use super::ffi::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize, GUID, HRESULT, QpcClock, RPC_E_CHANGED_MODE, WAVEFORMATEX,
    WAVEFORMATEXTENSIBLE,
};
use crate::audio::run_spatial_audio_engine;
use crate::json::JsonValue;
use crate::pak::AssetPack;
use crate::platform::SuiteResult;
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

pub fn run_suite(pak: Option<&AssetPack>) -> SuiteResult {
    let clock = QpcClock::new();
    let t0 = clock.now_ticks();

    let Some(pak) = pak else {
        let mut d = JsonValue::object();
        d.push_field("error", JsonValue::from("PAK missing"));
        return SuiteResult {
            id: "07_audio_spatial_48k",
            name: "48 kHz 3D Spatial Audio & WASAPI",
            passed: false,
            duration_ms: clock.elapsed_ms(t0, clock.now_ticks()),
            summary: "PAK unavailable".to_string(),
            details: d,
        };
    };

    let mut errors = Vec::new();
    let metrics = match run_spatial_audio_engine(pak, 150) {
        Ok(m) => {
            if m.nan_or_inf_count != 0 {
                errors.push(format!(
                    "Detected {} NaN/Inf audio samples",
                    m.nan_or_inf_count
                ));
            }
            if m.underruns != 0 {
                errors.push(format!("Detected {} audio underruns", m.underruns));
            }
            if m.peak_amplitude > 1.0 || m.peak_amplitude < 0.01 {
                errors.push(format!("Audio peak {} out of bounds", m.peak_amplitude));
            }
            Some(m)
        }
        Err(e) => {
            errors.push(e);
            None
        }
    };

    // Live WASAPI shared-mode capability probe (headless-safe)
    let wasapi = probe_wasapi();
    if let Err(ref e) = wasapi.probe_error {
        errors.push(e.clone());
    }

    let elapsed_ms = clock.elapsed_ms(t0, clock.now_ticks());
    let passed = errors.is_empty();

    let mut details = JsonValue::object();
    if let Some(ref m) = metrics {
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
    details.push_field("wasapi_status", JsonValue::from(wasapi.status.clone()));
    details.push_field(
        "wasapi_mix_rate_hz",
        JsonValue::from(wasapi.mix_sample_rate),
    );
    details.push_field(
        "wasapi_mix_channels",
        JsonValue::from(wasapi.mix_channels as u32),
    );
    details.push_field(
        "wasapi_48k_shared_supported",
        JsonValue::from(wasapi.shared_48k_supported),
    );
    if !errors.is_empty() {
        details.push_field("errors", JsonValue::from(errors.join("; ")));
    }

    let summary = if passed {
        if let Some(m) = metrics {
            format!(
                "48kHz {}ch 4-voice peak={:.3}, 0 NaN/underruns, WASAPI={}",
                m.channels, m.peak_amplitude, wasapi.status
            )
        } else {
            wasapi.status
        }
    } else {
        errors.join("; ")
    };

    SuiteResult {
        id: "07_audio_spatial_48k",
        name: "48 kHz 3D Spatial Audio & WASAPI",
        passed,
        duration_ms: elapsed_ms,
        summary,
        details,
    }
}

struct WasapiProbeResult {
    status: String,
    mix_sample_rate: u32,
    mix_channels: u16,
    shared_48k_supported: bool,
    probe_error: Result<(), String>,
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
            mix_sample_rate: 0,
            mix_channels: 0,
            shared_48k_supported: false,
            probe_error: Err(format!("CoInitializeEx failed: 0x{:08X}", hr_init as u32)),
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
            mix_sample_rate: 0,
            mix_channels: 0,
            shared_48k_supported: false,
            probe_error: Ok(()),
        };
    }
    let enumerator = unsafe { ComPtr::<()>::from_raw(enum_raw) }.unwrap();

    // IMMDeviceEnumerator::GetDefaultAudioEndpoint (slot 4)
    let mut dev_raw: *mut c_void = ptr::null_mut();
    let get_default: unsafe extern "system" fn(*mut c_void, u32, u32, *mut *mut c_void) -> HRESULT =
        unsafe { std::mem::transmute(*enumerator.vtbl().add(4)) };
    let hr_ep = unsafe { get_default(enumerator.as_ptr(), 0, 0, &mut dev_raw) };
    if hr_ep < 0 || dev_raw.is_null() {
        // 0x80070490 = ERROR_NOT_FOUND (normal on headless CI/servers)
        return WasapiProbeResult {
            status: "headless-no-endpoint".to_string(),
            mix_sample_rate: 0,
            mix_channels: 0,
            shared_48k_supported: false,
            probe_error: Ok(()),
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
            mix_sample_rate: 0,
            mix_channels: 0,
            shared_48k_supported: false,
            probe_error: Ok(()),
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

    // IAudioClient::IsFormatSupported (slot 7) for 48 kHz stereo float
    let target = WAVEFORMATEXTENSIBLE {
        Format: WAVEFORMATEX {
            wFormatTag: 0xFFFE, // WAVE_FORMAT_EXTENSIBLE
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
        probe_error: Ok(()),
    }
}
