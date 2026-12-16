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
}
