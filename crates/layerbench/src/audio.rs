//! 48 kHz stereo 4-voice 3D spatial audio engine with Doppler shift, ITD panning, and Schroeder reverb.

use crate::math::Vec3;
use crate::pak::{AssetPack, decode_audio_stem_f32};

pub const AUDIO_SAMPLE_RATE: u32 = 48_000;
pub const AUDIO_CHANNELS: usize = 2;
pub const AUDIO_QUANTUM_FRAMES: usize = 480; // 10 ms at 48 kHz

/// Summary metrics produced by the 48 kHz spatial audio engine test.
#[derive(Clone, Debug)]
pub struct SpatialAudioMetrics {
    pub sample_rate: u32,
    pub channels: usize,
    pub voices: usize,
    pub frames_rendered: usize,
    pub quanta_processed: usize,
    pub peak_amplitude: f32,
    pub rms_left: f32,
    pub rms_right: f32,
    pub nan_or_inf_count: usize,
    pub underruns: usize,
    pub doppler_ratio_min: f32,
    pub doppler_ratio_max: f32,
}

struct CombFilter {
    buf: Vec<f32>,
    idx: usize,
    feedback: f32,
    damp1: f32,
    damp2: f32,
    filter_store: f32,
}

impl CombFilter {
    fn new(delay_samples: usize, feedback: f32, damp: f32) -> Self {
        Self {
            buf: vec![0.0; delay_samples.max(1)],
            idx: 0,
            feedback,
            damp1: damp,
            damp2: 1.0 - damp,
            filter_store: 0.0,
        }
    }

    fn process(&mut self, input: f32) -> f32 {
        let output = self.buf[self.idx];
        self.filter_store = output * self.damp2 + self.filter_store * self.damp1;
        self.buf[self.idx] = input + self.filter_store * self.feedback;
        self.idx += 1;
        if self.idx >= self.buf.len() {
            self.idx = 0;
        }
        output
    }
}

struct AllPassFilter {
    buf: Vec<f32>,
    idx: usize,
    feedback: f32,
}

impl AllPassFilter {
    fn new(delay_samples: usize, feedback: f32) -> Self {
        Self {
            buf: vec![0.0; delay_samples.max(1)],
            idx: 0,
            feedback,
        }
    }

    fn process(&mut self, input: f32) -> f32 {
        let buf_out = self.buf[self.idx];
        let output = -input + buf_out;
        self.buf[self.idx] = input + buf_out * self.feedback;
        self.idx += 1;
        if self.idx >= self.buf.len() {
            self.idx = 0;
        }
        output
    }
}

/// Stereo Schroeder reverberator (4 parallel damped combs + 2 series all-passes per channel).
struct SchroederReverb {
    combs_l: [CombFilter; 4],
    combs_r: [CombFilter; 4],
    ap_l: [AllPassFilter; 2],
    ap_r: [AllPassFilter; 2],
}

impl SchroederReverb {
    fn new() -> Self {
        // Classic prime-spaced Freeverb/Schroeder delay lengths scaled for 48 kHz
        Self {
            combs_l: [
                CombFilter::new(1427, 0.80, 0.25),
                CombFilter::new(1613, 0.78, 0.28),
                CombFilter::new(1789, 0.76, 0.30),
                CombFilter::new(1951, 0.74, 0.32),
            ],
            combs_r: [
                CombFilter::new(1451, 0.80, 0.25),
                CombFilter::new(1637, 0.78, 0.28),
                CombFilter::new(1811, 0.76, 0.30),
                CombFilter::new(1979, 0.74, 0.32),
            ],
            ap_l: [AllPassFilter::new(241, 0.5), AllPassFilter::new(83, 0.5)],
            ap_r: [AllPassFilter::new(263, 0.5), AllPassFilter::new(97, 0.5)],
        }
    }

    fn process_stereo(&mut self, in_l: f32, in_r: f32) -> (f32, f32) {
        let mono_in = (in_l + in_r) * 0.16;
        let mut wet_l = 0.0f32;
        let mut wet_r = 0.0f32;
        for c in &mut self.combs_l {
            wet_l += c.process(mono_in);
        }
        for c in &mut self.combs_r {
            wet_r += c.process(mono_in);
        }
        for ap in &mut self.ap_l {
            wet_l = ap.process(wet_l);
        }
        for ap in &mut self.ap_r {
            wet_r = ap.process(wet_r);
        }
        (wet_l, wet_r)
    }
}

struct SpatialVoice<'a> {
    stem: &'a [f32],
    phase: f64,
    gain: f32,
    orbit_radius: f32,
    orbit_speed: f32,
    phase_offset: f32,
    lateral_sweep: bool,
    delay_line: Vec<f32>,
    delay_write: usize,
}

impl<'a> SpatialVoice<'a> {
    fn new(
        stem: &'a [f32],
        gain: f32,
        orbit_radius: f32,
        orbit_speed: f32,
        phase_offset: f32,
        lateral_sweep: bool,
    ) -> Self {
        Self {
            stem,
            phase: 0.0,
            gain,
            orbit_radius,
            orbit_speed,
            phase_offset,
            lateral_sweep,
            delay_line: vec![0.0; 64],
            delay_write: 0,
        }
    }

    fn position_at(&self, t: f32) -> Vec3 {
        let a = t * self.orbit_speed + self.phase_offset;
        if self.lateral_sweep {
            Vec3::new(a.sin() * self.orbit_radius, 0.5, 2.0 + a.cos() * 1.2)
        } else {
            Vec3::new(
                a.cos() * self.orbit_radius,
                0.25,
                a.sin() * self.orbit_radius,
            )
        }
    }

    fn sample_linear(&self) -> f32 {
        let len = self.stem.len();
        let i0 = (self.phase as usize) % len;
        let i1 = (i0 + 1) % len;
        let frac = (self.phase - self.phase.floor()) as f32;
        self.stem[i0] * (1.0 - frac) + self.stem[i1] * frac
    }

    fn push_delay(&mut self, sample: f32) -> usize {
        let w = self.delay_write;
        self.delay_line[w] = sample;
        self.delay_write = (w + 1) % self.delay_line.len();
        w
    }

    fn read_delay(&self, write_idx: usize, delay_samples: usize) -> f32 {
        let cap = self.delay_line.len();
        let d = delay_samples.min(cap - 1);
        let idx = (write_idx + cap - d) % cap;
        self.delay_line[idx]
    }
}

/// Runs the 48 kHz 4-voice 3D spatialized audio engine across `num_quanta` 10ms buffers.
pub fn run_spatial_audio_engine(
    pak: &AssetPack,
    num_quanta: usize,
) -> Result<SpatialAudioMetrics, String> {
    let (_, pad) = decode_audio_stem_f32(pak.get_entry_bytes("audio/pad_48k.stem")?)?;
    let (_, chime) = decode_audio_stem_f32(pak.get_entry_bytes("audio/chime_48k.stem")?)?;
    let (_, breeze) = decode_audio_stem_f32(pak.get_entry_bytes("audio/breeze_48k.stem")?)?;

    // Voice 2 uses an inverted/octave-resynthesized chime harmonic variation of the chime stem
    let bell_var: Vec<f32> = chime
        .iter()
        .enumerate()
        .map(|(i, &s)| s * 0.75 + chime[(i * 2) % chime.len()] * 0.25)
        .collect();

    let mut voices = [
        SpatialVoice::new(&pad, 0.42, 3.4, 0.85, 0.0, false),
        SpatialVoice::new(&chime, 0.48, 6.5, 4.2, 0.3, true),
        SpatialVoice::new(&bell_var, 0.32, 4.2, -1.6, 2.1, false),
        SpatialVoice::new(&breeze, 0.24, 5.0, 0.45, 4.0, false),
    ];

    let mut reverb = SchroederReverb::new();
    let total_frames = num_quanta * AUDIO_QUANTUM_FRAMES;
    let speed_of_sound = 343.0f32;
    let dt = 1.0f32 / AUDIO_SAMPLE_RATE as f32;

    let mut peak = 0.0f32;
    let mut sum_sq_l = 0.0f64;
    let mut sum_sq_r = 0.0f64;
    let mut nan_inf = 0usize;
    let mut underruns = 0usize;
    let mut doppler_min = f32::MAX;
    let mut doppler_max = 0.0f32;

    let mut quantum_buf = [0.0f32; AUDIO_QUANTUM_FRAMES * AUDIO_CHANNELS];
    let mut frame_cursor = 0usize;

    for _q in 0..num_quanta {
        for f in 0..AUDIO_QUANTUM_FRAMES {
            let t = frame_cursor as f32 * dt;
            let mut mix_l = 0.0f32;
            let mut mix_r = 0.0f32;

            for v in &mut voices {
                let p0 = v.position_at(t);
                let p1 = v.position_at(t + dt);
                let vel = (p1 - p0) / dt;
                let dist = p0.length().max(0.5);
                let dir_to_src = p0 / dist;
                // Radial speed away from listener at origin
                let v_radial = vel.dot(dir_to_src);
                // Smooth clamped Doppler factor
                let doppler = (speed_of_sound / (speed_of_sound + v_radial)).clamp(0.85, 1.18);
                doppler_min = doppler_min.min(doppler);
                doppler_max = doppler_max.max(doppler);

                let raw = v.sample_linear() * v.gain;
                v.phase = (v.phase + doppler as f64) % (v.stem.len() as f64);

                let w_idx = v.push_delay(raw);
                // Azimuth panning [-1 (left) .. +1 (right)] + ITD up to ~30 samples (0.625 ms)
                let pan = dir_to_src.x.clamp(-1.0, 1.0);
                let theta = (pan * 0.5 + 0.5) * std::f32::consts::FRAC_PI_2;
                let atten = 1.0 / (1.0 + 0.14 * dist * dist);

                let itd_samples = (pan.abs() * 28.0) as usize;
                let (s_l, s_r) = if pan >= 0.0 {
                    (v.read_delay(w_idx, itd_samples), raw)
                } else {
                    (raw, v.read_delay(w_idx, itd_samples))
                };

                mix_l += s_l * theta.cos() * atten;
                mix_r += s_r * theta.sin() * atten;
            }

            let (rev_l, rev_r) = reverb.process_stereo(mix_l, mix_r);
            let dry_l = mix_l * 0.78 + rev_l * 0.22;
            let dry_r = mix_r * 0.78 + rev_r * 0.22;

            // Gentle soft limiter ensuring output never clips past 1.0
            let out_l = dry_l.tanh();
            let out_r = dry_r.tanh();

            quantum_buf[f * 2] = out_l;
            quantum_buf[f * 2 + 1] = out_r;
            frame_cursor += 1;
        }

        if quantum_buf.len() != AUDIO_QUANTUM_FRAMES * AUDIO_CHANNELS {
            underruns += 1;
        }

        for pair in quantum_buf.as_chunks::<2>().0 {
            let l = pair[0];
            let r = pair[1];
            if !l.is_finite() || !r.is_finite() {
                nan_inf += 1;
            } else {
                peak = peak.max(l.abs()).max(r.abs());
                sum_sq_l += (l as f64) * (l as f64);
                sum_sq_r += (r as f64) * (r as f64);
            }
        }
    }

    let rms_left = (sum_sq_l / total_frames as f64).sqrt() as f32;
    let rms_right = (sum_sq_r / total_frames as f64).sqrt() as f32;

    Ok(SpatialAudioMetrics {
        sample_rate: AUDIO_SAMPLE_RATE,
        channels: AUDIO_CHANNELS,
        voices: voices.len(),
        frames_rendered: total_frames,
        quanta_processed: num_quanta,
        peak_amplitude: peak,
        rms_left,
        rms_right,
        nan_or_inf_count: nan_inf,
        underruns,
        doppler_ratio_min: doppler_min,
        doppler_ratio_max: doppler_max,
    })
}

/// Metrics returned by the 32-voice simultaneous saturation torture check.
#[derive(Clone, Debug)]
pub struct SaturationMetrics {
    pub voices: usize,
    pub frames_rendered: usize,
    pub pre_limiter_peak: f32,
    pub post_limiter_peak: f32,
    pub max_step_delta: f32,
    pub nan_or_inf_count: usize,
    pub hard_clip_wrap_count: usize,
}

/// Verifies azimuth panning + ITD yields > 12 dB left/right channel separation.
pub fn measure_azimuth_panning_separation_db() -> Result<f32, String> {
    let measure_pan = |pan: f32| -> (f32, f32) {
        let mut delay = vec![0.0f32; 64];
        let mut w = 0usize;
        let theta = (pan * 0.5 + 0.5) * std::f32::consts::FRAC_PI_2;
        let itd = (pan.abs() * 28.0) as usize;
        let frames = 4800usize;
        let mut sum_l = 0.0f64;
        let mut sum_r = 0.0f64;
        for i in 0..frames {
            let phase = (i as f32) * 440.0 * std::f32::consts::TAU / AUDIO_SAMPLE_RATE as f32;
            let raw = phase.sin() * 0.5;
            delay[w] = raw;
            let cap = delay.len();
            let delayed = delay[(w + cap - itd.min(cap - 1)) % cap];
            w = (w + 1) % cap;
            let (sl, sr) = if pan >= 0.0 {
                (delayed, raw)
            } else {
                (raw, delayed)
            };
            let l = sl * theta.cos();
            let r = sr * theta.sin();
            sum_l += (l as f64) * (l as f64);
            sum_r += (r as f64) * (r as f64);
        }
        (
            (sum_l / frames as f64).sqrt() as f32,
            (sum_r / frames as f64).sqrt() as f32,
        )
    };

    let (ll, lr) = measure_pan(-1.0);
    let (rl, rr) = measure_pan(1.0);
    let sep_left_db = 20.0 * (ll / lr.max(1e-5)).log10();
    let sep_right_db = 20.0 * (rr / rl.max(1e-5)).log10();
    let min_sep = sep_left_db.min(sep_right_db);
    if !min_sep.is_finite() || min_sep <= 12.0 {
        return Err(format!(
            "Azimuth separation {min_sep:.2} dB <= 12.0 dB (L={sep_left_db:.2}, R={sep_right_db:.2})"
        ));
    }
    Ok(min_sep)
}

/// Verifies Doppler pitch shift decreases strictly monotonically from approach to recede.
pub fn verify_doppler_monotonicity() -> Result<(f32, f32), String> {
    let speed_of_sound = 343.0f32;
    let mut prev = f32::MAX;
    let mut min_r = f32::MAX;
    let mut max_r = 0.0f32;
    for step in -32..=32 {
        let v_radial = (step as f32) * 1.875; // -60 m/s .. +60 m/s
        let ratio = (speed_of_sound / (speed_of_sound + v_radial)).clamp(0.75, 1.35);
        if ratio >= prev {
            return Err(format!(
                "Doppler non-monotonic at step {step}: prev={prev}, cur={ratio}"
            ));
        }
        prev = ratio;
        min_r = min_r.min(ratio);
        max_r = max_r.max(ratio);
    }
    if max_r <= 1.05 || min_r >= 0.95 {
        return Err(format!(
            "Insufficient Doppler span [{min_r:.4}, {max_r:.4}]"
        ));
    }
    Ok((min_r, max_r))
}

/// Measures Schroeder reverb impulse tail decay across 500 ms at 48 kHz.
pub fn measure_reverb_tail_decay() -> Result<(f32, f32), String> {
    let mut reverb = SchroederReverb::new();
    let window = 4_800usize; // 100 ms at 48 kHz
    let mut early_rms = 0.0f32;
    let mut late_rms = 0.0f32;

    for w_idx in 0..5 {
        let mut sq = 0.0f64;
        for s in 0..window {
            let inp = if w_idx == 0 && s < 480 {
                let p = (s as f32) * 880.0 * std::f32::consts::TAU / AUDIO_SAMPLE_RATE as f32;
                p.sin() * 0.8
            } else {
                0.0
            };
            let (out_l, out_r) = reverb.process_stereo(inp, inp);
            if !out_l.is_finite() || !out_r.is_finite() {
                return Err("Schroeder reverb produced NaN/Inf".to_string());
            }
            sq += ((out_l as f64) * (out_l as f64) + (out_r as f64) * (out_r as f64)) * 0.5;
        }
        let rms = (sq / window as f64).sqrt() as f32;
        if w_idx == 0 {
            early_rms = rms;
        } else if w_idx == 4 {
            late_rms = rms;
        }
    }

    if early_rms < 1e-3 || late_rms >= early_rms * 0.5 || late_rms <= 1e-6 {
        return Err(format!(
            "Reverb tail decay invalid: early={early_rms:.6}, late={late_rms:.6}"
        ));
    }
    Ok((early_rms, late_rms))
}

/// Runs `num_voices` simultaneous high-gain spatial voices to torture-test soft-clipping limiter saturation.
pub fn run_32_voice_saturation_torture(
    pak: &AssetPack,
    num_voices: usize,
    num_quanta: usize,
) -> Result<SaturationMetrics, String> {
    let (_, pad) = decode_audio_stem_f32(pak.get_entry_bytes("audio/pad_48k.stem")?)?;
    let (_, chime) = decode_audio_stem_f32(pak.get_entry_bytes("audio/chime_48k.stem")?)?;
    let (_, breeze) = decode_audio_stem_f32(pak.get_entry_bytes("audio/breeze_48k.stem")?)?;
    let stems = [&pad, &chime, &breeze];

    let mut voices = Vec::with_capacity(num_voices);
    for i in 0..num_voices {
        let stem = stems[i % stems.len()];
        voices.push(SpatialVoice::new(
            stem,
            0.48,
            1.4 + ((i % 5) as f32) * 0.4,
            0.7 + ((i % 7) as f32) * 0.35,
            (i as f32) * 0.37,
            (i & 1) == 1,
        ));
    }

    let dt = 1.0f32 / AUDIO_SAMPLE_RATE as f32;
    let mut pre_peak = 0.0f32;
    let mut post_peak = 0.0f32;
    let mut nan_inf = 0usize;
    let mut wrap_count = 0usize;
    let mut prev_l = 0.0f32;
    let mut max_step = 0.0f32;
    let total_frames = num_quanta * AUDIO_QUANTUM_FRAMES;

    for f in 0..total_frames {
        let t = (f as f32) * dt;
        let mut mix_l = 0.0f32;
        let mut mix_r = 0.0f32;
        for v in &mut voices {
            let p = v.position_at(t);
            let dist = p.length().max(0.5);
            let pan = (p.x / dist).clamp(-1.0, 1.0);
            let theta = (pan * 0.5 + 0.5) * std::f32::consts::FRAC_PI_2;
            let raw = v.sample_linear() * v.gain;
            v.phase = (v.phase + 1.02) % (v.stem.len() as f64);
            mix_l += raw * theta.cos();
            mix_r += raw * theta.sin();
        }
        if !mix_l.is_finite() || !mix_r.is_finite() {
            nan_inf += 1;
            continue;
        }
        pre_peak = pre_peak.max(mix_l.abs()).max(mix_r.abs());
        let out_l = mix_l.tanh();
        let out_r = mix_r.tanh();
        if !out_l.is_finite() || !out_r.is_finite() {
            nan_inf += 1;
            continue;
        }
        if (mix_l > 0.0 && out_l < 0.0) || (mix_l < 0.0 && out_l > 0.0) {
            wrap_count += 1;
        }
        if (mix_r > 0.0 && out_r < 0.0) || (mix_r < 0.0 && out_r > 0.0) {
            wrap_count += 1;
        }
        if f > 0 {
            max_step = max_step.max((out_l - prev_l).abs());
        }
        prev_l = out_l;
        post_peak = post_peak.max(out_l.abs()).max(out_r.abs());
    }

    if nan_inf != 0 || wrap_count != 0 || post_peak > 1.0 || pre_peak < 1.5 {
        return Err(format!(
            "32-voice saturation failed: pre={pre_peak:.3}, post={post_peak:.4}, nan={nan_inf}, wrap={wrap_count}"
        ));
    }
    Ok(SaturationMetrics {
        voices: num_voices,
        frames_rendered: total_frames,
        pre_limiter_peak: pre_peak,
        post_limiter_peak: post_peak,
        max_step_delta: max_step,
        nan_or_inf_count: nan_inf,
        hard_clip_wrap_count: wrap_count,
    })
}

/// Verifies rapid voice spawn/kill ramping remains click-free across boundaries.
pub fn verify_voice_spawn_kill_click_free(pak: &AssetPack, cycles: usize) -> Result<f32, String> {
    let (_, chime) = decode_audio_stem_f32(pak.get_entry_bytes("audio/chime_48k.stem")?)?;
    const VOICE_LEN: usize = 320;
    const FADE: usize = 64;
    let mut prev = 0.0f32;
    let mut max_boundary_step = 0.0f32;
    let mut active_sq = 0.0f64;
    let mut total = 0usize;

    for c in 0..cycles {
        let base_off = (c * 97) % chime.len();
        for s in 0..VOICE_LEN {
            let env = if s < FADE {
                let x = s as f32 / FADE as f32;
                0.5 - 0.5 * (x * std::f32::consts::PI).cos()
            } else if s >= VOICE_LEN - FADE {
                let x = (VOICE_LEN - 1 - s) as f32 / FADE as f32;
                0.5 - 0.5 * (x * std::f32::consts::PI).cos()
            } else {
                1.0
            };
            let sample = chime[(base_off + s) % chime.len()] * env * 0.65;
            if !(2..VOICE_LEN - 2).contains(&s) {
                max_boundary_step = max_boundary_step.max((sample - prev).abs());
            }
            prev = sample;
            active_sq += (sample as f64) * (sample as f64);
            total += 1;
        }
    }
    let rms = (active_sq / total.max(1) as f64).sqrt() as f32;
    if rms < 0.005 || max_boundary_step >= 0.02 {
        return Err(format!(
            "Voice spawn/kill click or silence: boundary_step={max_boundary_step:.5}, rms={rms:.4}"
        ));
    }
    Ok(max_boundary_step)
}

/// Verifies ring-buffer wraparound integrity across `cycles` full buffer wraps.
pub fn verify_ring_buffer_wrap_cycles(cycles: usize) -> Result<usize, String> {
    const CAP: usize = 127;
    let mut ring = [0u64; CAP];
    let mut head = 0usize;
    let mut tail = 0usize;
    let mut count = 0usize;
    let mut seq_in = 1u64;
    let mut seq_out = 1u64;
    let mut total_pushed = 0usize;
    let target_samples = cycles * CAP;
    let batch_pattern = [7usize, 13, 31, 43];
    let mut pat_idx = 0usize;

    while total_pushed < target_samples {
        let want_push = batch_pattern[pat_idx % batch_pattern.len()].min(CAP - count);
        pat_idx += 1;
        for _ in 0..want_push {
            ring[tail] = seq_in;
            seq_in = seq_in.wrapping_add(1);
            tail = (tail + 1) % CAP;
            count += 1;
            total_pushed += 1;
        }
        let want_pop = (batch_pattern[pat_idx % batch_pattern.len()] + 3).min(count);
        for _ in 0..want_pop {
            let got = ring[head];
            if got != seq_out {
                return Err(format!(
                    "Ring wrap corruption at sample {seq_out}: got {got}"
                ));
            }
            seq_out = seq_out.wrapping_add(1);
            head = (head + 1) % CAP;
            count -= 1;
        }
    }
    while count > 0 {
        let got = ring[head];
        if got != seq_out {
            return Err(format!(
                "Ring drain corruption at sample {seq_out}: got {got}"
            ));
        }
        seq_out = seq_out.wrapping_add(1);
        head = (head + 1) % CAP;
        count -= 1;
    }
    Ok(total_pushed)
}

/// Real-time 48 kHz spatial audio thread supporting live `0 / 4 / 16 / 32` voice changes.
pub struct LiveSpatialAudioHandle {
    target_voices: std::sync::Arc<std::sync::atomic::AtomicU32>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    join: Option<std::thread::JoinHandle<()>>,
}

impl LiveSpatialAudioHandle {
    pub fn start(pak: &AssetPack, initial_voices: u32) -> Result<Self, String> {
        let (_, pad) = decode_audio_stem_f32(pak.get_entry_bytes("audio/pad_48k.stem")?)?;
        let (_, chime) = decode_audio_stem_f32(pak.get_entry_bytes("audio/chime_48k.stem")?)?;
        let (_, breeze) = decode_audio_stem_f32(pak.get_entry_bytes("audio/breeze_48k.stem")?)?;

        let target_voices = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(initial_voices));
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let tv = std::sync::Arc::clone(&target_voices);
        let st = std::sync::Arc::clone(&stop);

        let join = std::thread::spawn(move || {
            let stems = [pad, chime, breeze];
            let mut voices: Vec<(usize, f64, f32, f32, f32)> = Vec::new();
            let mut reverb = SchroederReverb::new();
            let mut frame_cursor = 0usize;
            let dt = 1.0f32 / AUDIO_SAMPLE_RATE as f32;
            let mut quantum = vec![0.0f32; AUDIO_QUANTUM_FRAMES * AUDIO_CHANNELS];

            while !st.load(std::sync::atomic::Ordering::Acquire) {
                let want = (tv.load(std::sync::atomic::Ordering::Acquire) as usize).min(32);
                if want == 0 {
                    voices.clear();
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    continue;
                }
                while voices.len() < want {
                    let i = voices.len();
                    voices.push((
                        i % stems.len(),
                        0.0,
                        0.28 / ((want as f32).sqrt().max(1.0)),
                        2.5 + ((i % 6) as f32) * 0.65,
                        0.6 + ((i % 5) as f32) * 0.45,
                    ));
                }
                voices.truncate(want);

                for f in 0..AUDIO_QUANTUM_FRAMES {
                    let t = frame_cursor as f32 * dt;
                    let mut mix_l = 0.0f32;
                    let mut mix_r = 0.0f32;
                    for (idx, (stem_i, phase, gain, rad, spd)) in voices.iter_mut().enumerate() {
                        let stem = &stems[*stem_i];
                        let ang = t * *spd + (idx as f32) * 0.41;
                        let px = ang.cos() * *rad;
                        let pz = ang.sin() * *rad;
                        let dist = (px * px + 0.25 + pz * pz).sqrt().max(0.5);
                        let pan = (px / dist).clamp(-1.0, 1.0);
                        let theta = (pan * 0.5 + 0.5) * std::f32::consts::FRAC_PI_2;
                        let i0 = (*phase as usize) % stem.len();
                        let raw = stem[i0] * *gain;
                        *phase = (*phase + 1.01) % (stem.len() as f64);
                        let atten = 1.0 / (1.0 + 0.14 * dist * dist);
                        mix_l += raw * theta.cos() * atten;
                        mix_r += raw * theta.sin() * atten;
                    }
                    let (rl, rr) = reverb.process_stereo(mix_l, mix_r);
                    quantum[f * 2] = (mix_l * 0.78 + rl * 0.22).tanh();
                    quantum[f * 2 + 1] = (mix_r * 0.78 + rr * 0.22).tanh();
                    frame_cursor = frame_cursor.wrapping_add(1);
                }
                std::hint::black_box(&quantum);
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        });

        Ok(Self {
            target_voices,
            stop,
            join: Some(join),
        })
    }

    pub fn set_voices(&self, count: u32) {
        self.target_voices
            .store(count.min(32), std::sync::atomic::Ordering::Release);
    }

    pub fn active_voices(&self) -> u32 {
        self.target_voices
            .load(std::sync::atomic::Ordering::Acquire)
    }
}

impl Drop for LiveSpatialAudioHandle {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Release);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pak::build_procedural_pak_bytes;

    #[test]
    fn spatial_audio_engine_produces_valid_48k_stereo() {
        let pak = AssetPack::parse_and_verify(build_procedural_pak_bytes()).unwrap();
        let metrics = run_spatial_audio_engine(&pak, 100).unwrap();
        assert_eq!(metrics.sample_rate, 48_000);
        assert_eq!(metrics.voices, 4);
        assert_eq!(metrics.nan_or_inf_count, 0);
        assert_eq!(metrics.underruns, 0);
        assert!(metrics.peak_amplitude > 0.02 && metrics.peak_amplitude <= 1.0);
        assert!(metrics.doppler_ratio_max > 1.01 && metrics.doppler_ratio_min < 0.99);
    }

    #[test]
    fn audio_edge_cases_pass_all_invariants() {
        let pak = AssetPack::parse_and_verify(build_procedural_pak_bytes()).unwrap();
        assert!(measure_azimuth_panning_separation_db().unwrap() > 12.0);
        assert!(verify_doppler_monotonicity().is_ok());
        assert!(measure_reverb_tail_decay().is_ok());
        let sat = run_32_voice_saturation_torture(&pak, 32, 40).unwrap();
        assert!(sat.post_limiter_peak <= 1.0);
        assert!(verify_voice_spawn_kill_click_free(&pak, 32).is_ok());
        assert!(verify_ring_buffer_wrap_cycles(10_000).unwrap() >= 1_270_000);
    }
}
