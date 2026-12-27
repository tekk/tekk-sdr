use std::f32::consts::PI;
use std::f64::consts::TAU;

use num_complex::Complex32;

/// Fast quadrature Numerically Controlled Oscillator using complex multiplication recurrence
/// with periodic renormalization to eliminate floating-point drift.
#[derive(Debug, Clone)]
pub struct Nco {
    osc: Complex32,
    step: Complex32,
    freq_hz: f64,
    sample_rate: f64,
    counter: u32,
}

impl Default for Nco {
    fn default() -> Self {
        Self::new(0.0, 2_400_000.0)
    }
}

impl Nco {
    pub fn new(freq_hz: f64, sample_rate: f64) -> Self {
        let mut s = Self {
            osc: Complex32::new(1.0, 0.0),
            step: Complex32::new(1.0, 0.0),
            freq_hz: 0.0,
            sample_rate: sample_rate.max(1.0),
            counter: 0,
        };
        s.set_frequency(freq_hz, sample_rate);
        s
    }

    pub fn set_frequency(&mut self, freq_hz: f64, sample_rate: f64) {
        let sr = sample_rate.max(1.0);
        if (self.freq_hz - freq_hz).abs() < 0.05 && (self.sample_rate - sr).abs() < 0.5 {
            return;
        }
        self.freq_hz = freq_hz;
        self.sample_rate = sr;
        let dphi = -TAU * (freq_hz / sr);
        self.step = Complex32::new(dphi.cos() as f32, dphi.sin() as f32);
    }

    #[inline]
    pub fn mix_next(&mut self, sample: Complex32) -> Complex32 {
        let out = sample * self.osc;
        self.osc *= self.step;
        self.counter = self.counter.wrapping_add(1);
        if self.counter & 0x1FF == 0 {
            let mag = (self.osc.re * self.osc.re + self.osc.im * self.osc.im).sqrt();
            if mag > 1e-6 {
                self.osc /= mag;
            } else {
                self.osc = Complex32::new(1.0, 0.0);
            }
        }
        out
    }
}

fn sinc(x: f32) -> f32 {
    if x.abs() < 1e-6 {
        1.0
    } else {
        let px = PI * x;
        px.sin() / px
    }
}

fn blackman_window(i: usize, len: usize) -> f32 {
    if len <= 1 {
        return 1.0;
    }
    let a0 = 0.42;
    let a1 = 0.50;
    let a2 = 0.08;
    let phase = 2.0 * PI * (i as f32) / ((len - 1) as f32);
    a0 - a1 * phase.cos() + a2 * (2.0 * phase).cos()
}

/// Polyphase/stride FIR low-pass decimator: computes FIR dot-product only once per `decim` samples.
#[derive(Debug, Clone)]
pub struct ComplexFirDecimator {
    decim: usize,
    taps: Vec<f32>,
    history: Vec<Complex32>,
    write_pos: usize,
    phase: usize,
    configured_sr: f32,
    configured_cutoff: f32,
}

impl Default for ComplexFirDecimator {
    fn default() -> Self {
        Self::new(2_400_000.0, 240_000.0)
    }
}

impl ComplexFirDecimator {
    pub fn new(input_sr: f32, target_if_sr: f32) -> Self {
        let mut d = Self {
            decim: 1,
            taps: vec![1.0],
            history: vec![Complex32::new(0.0, 0.0); 2],
            write_pos: 0,
            phase: 0,
            configured_sr: 0.0,
            configured_cutoff: 0.0,
        };
        d.configure(input_sr, target_if_sr);
        d
    }

    pub fn configure(&mut self, input_sr: f32, target_if_sr: f32) -> f32 {
        let in_sr = input_sr.max(1000.0);
        let tgt = target_if_sr.max(8000.0);
        let decim = ((in_sr / tgt).floor() as usize).max(1);
        let out_sr = in_sr / decim as f32;
        let cutoff = 0.45 * out_sr;

        if decim == self.decim
            && (self.configured_sr - in_sr).abs() < 1.0
            && (self.configured_cutoff - cutoff).abs() < 1.0
        {
            return out_sr;
        }

        self.decim = decim;
        self.configured_sr = in_sr;
        self.configured_cutoff = cutoff;

        if decim == 1 {
            self.taps = vec![1.0];
            self.history = vec![Complex32::new(0.0, 0.0); 2];
            self.write_pos = 0;
            self.phase = 0;
            return out_sr;
        }

        // Keep tap count proportional to decimation factor while bounding WASM CPU budget
        let num_taps = ((decim * 4) | 1).clamp(15, 191);
        let fc_norm = (cutoff / in_sr).clamp(0.0005, 0.49);
        let mid = (num_taps - 1) as f32 * 0.5;
        let mut taps = Vec::with_capacity(num_taps);
        let mut sum = 0.0f32;
        for i in 0..num_taps {
            let n = i as f32 - mid;
            let h = 2.0 * fc_norm * sinc(2.0 * fc_norm * n) * blackman_window(i, num_taps);
            taps.push(h);
            sum += h;
        }
        if sum.abs() > 1e-6 {
            for h in &mut taps {
                *h /= sum;
            }
        }
        self.taps = taps;
        // Double-buffered ring history avoids modulo inside inner dot-product
        self.history = vec![Complex32::new(0.0, 0.0); num_taps * 2];
        self.write_pos = 0;
        self.phase = 0;
        out_sr
    }

    pub fn output_sample_rate(&self) -> f32 {
        self.configured_sr / self.decim.max(1) as f32
    }

    pub fn process_block(&mut self, nco: &mut Nco, input: &[Complex32], out: &mut Vec<Complex32>) {
        out.clear();
        if self.decim <= 1 {
            out.reserve(input.len());
            for &s in input {
                out.push(nco.mix_next(s));
            }
            return;
        }

        let ntaps = self.taps.len();
        out.reserve(input.len() / self.decim + 2);
        for &raw in input {
            let mixed = nco.mix_next(raw);
            self.history[self.write_pos] = mixed;
            self.history[self.write_pos + ntaps] = mixed;
            self.write_pos += 1;
            if self.write_pos >= ntaps {
                self.write_pos = 0;
            }

            self.phase += 1;
            if self.phase >= self.decim {
                self.phase = 0;
                let slice = &self.history[self.write_pos..self.write_pos + ntaps];
                let mut acc_re = 0.0f32;
                let mut acc_im = 0.0f32;
                for (s, &h) in slice.iter().zip(self.taps.iter()) {
                    acc_re += s.re * h;
                    acc_im += s.im * h;
                }
                out.push(Complex32::new(acc_re, acc_im));
            }
        }
    }
}

/// Analytic complex FIR bandpass filter supporting both symmetric (WFM/NFM/AM/CW/RAW)
/// and asymmetric single-sideband (USB `[+80, +BW]`, LSB `[-BW, -80]`) passbands.
#[derive(Debug, Clone)]
pub struct ComplexBandpassFir {
    taps: Vec<Complex32>,
    history: Vec<Complex32>,
    write_pos: usize,
    sample_rate: f32,
    low_hz: f32,
    high_hz: f32,
}

impl Default for ComplexBandpassFir {
    fn default() -> Self {
        Self::new(240_000.0, -100_000.0, 100_000.0, 63)
    }
}

impl ComplexBandpassFir {
    pub fn new(sample_rate: f32, low_hz: f32, high_hz: f32, num_taps: usize) -> Self {
        let mut f = Self {
            taps: Vec::new(),
            history: Vec::new(),
            write_pos: 0,
            sample_rate: 0.0,
            low_hz: 0.0,
            high_hz: 0.0,
        };
        f.configure(sample_rate, low_hz, high_hz, num_taps);
        f
    }

    pub fn configure(&mut self, sample_rate: f32, low_hz: f32, high_hz: f32, num_taps: usize) {
        let sr = sample_rate.max(1000.0);
        let nyq = 0.485 * sr;
        let lo = low_hz.clamp(-nyq, nyq);
        let hi = high_hz.clamp(lo + 40.0, nyq);
        let ntaps = (num_taps | 1).clamp(21, 127);

        if ntaps == self.taps.len()
            && (self.sample_rate - sr).abs() < 1.0
            && (self.low_hz - lo).abs() < 1.0
            && (self.high_hz - hi).abs() < 1.0
        {
            return;
        }

        self.sample_rate = sr;
        self.low_hz = lo;
        self.high_hz = hi;

        let f_center = 0.5 * (lo + hi);
        let f_half_bw = (0.5 * (hi - lo)).max(20.0);
        let fc_norm = (f_half_bw / sr).clamp(0.001, 0.49);
        let shift_norm = f_center / sr;
        let mid = (ntaps - 1) as f32 * 0.5;

        let mut proto = Vec::with_capacity(ntaps);
        let mut sum = 0.0f32;
        for i in 0..ntaps {
            let n = i as f32 - mid;
            let h = 2.0 * fc_norm * sinc(2.0 * fc_norm * n) * blackman_window(i, ntaps);
            proto.push(h);
            sum += h;
        }
        let inv_sum = if sum.abs() > 1e-6 { 1.0 / sum } else { 1.0 };

        let mut taps = Vec::with_capacity(ntaps);
        for (i, &h_lp) in proto.iter().enumerate() {
            let n = i as f32 - mid;
            let angle = 2.0 * PI * shift_norm * n;
            let h = h_lp * inv_sum;
            // Time-reversed ordering since we correlate forward over `[write_pos .. write_pos + ntaps]`
            taps.push(Complex32::new(h * angle.cos(), h * angle.sin()));
        }
        taps.reverse();

        if self.history.len() != ntaps * 2 {
            self.history = vec![Complex32::new(0.0, 0.0); ntaps * 2];
            self.write_pos = 0;
        }
        self.taps = taps;
    }

    #[inline]
    pub fn process_sample(&mut self, x: Complex32) -> Complex32 {
        let ntaps = self.taps.len();
        self.history[self.write_pos] = x;
        self.history[self.write_pos + ntaps] = x;
        self.write_pos += 1;
        if self.write_pos >= ntaps {
            self.write_pos = 0;
        }

        let slice = &self.history[self.write_pos..self.write_pos + ntaps];
        let mut acc = Complex32::new(0.0, 0.0);
        for (&s, &h) in slice.iter().zip(self.taps.iter()) {
            acc += s * h;
        }
        acc
    }
}

/// 2nd-order Butterworth Biquad Low-Pass Filter for audio post-filtering (15 kHz WFM, 3.5 kHz voice).
#[derive(Debug, Clone)]
pub struct BiquadLowPass {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
    configured_sr: f32,
    configured_fc: f32,
}

impl Default for BiquadLowPass {
    fn default() -> Self {
        Self::new(48_000.0, 15_000.0)
    }
}

impl BiquadLowPass {
    pub fn new(sample_rate: f32, cutoff_hz: f32) -> Self {
        let mut f = Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            z1: 0.0,
            z2: 0.0,
            configured_sr: 0.0,
            configured_fc: 0.0,
        };
        f.configure(sample_rate, cutoff_hz);
        f
    }

    pub fn configure(&mut self, sample_rate: f32, cutoff_hz: f32) {
        let sr = sample_rate.max(1000.0);
        let fc = cutoff_hz.clamp(100.0, 0.48 * sr);
        if (self.configured_sr - sr).abs() < 1.0 && (self.configured_fc - fc).abs() < 1.0 {
            return;
        }
        self.configured_sr = sr;
        self.configured_fc = fc;

        let w0 = 2.0 * PI * fc / sr;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let alpha = sin_w0 / std::f32::consts::SQRT_2;

        let a0 = 1.0 + alpha;
        self.b0 = ((1.0 - cos_w0) * 0.5) / a0;
        self.b1 = (1.0 - cos_w0) / a0;
        self.b2 = self.b0;
        self.a1 = (-2.0 * cos_w0) / a0;
        self.a2 = (1.0 - alpha) / a0;
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

/// FM De-emphasis single-pole IIR filter (50 µs Europe / 75 µs Americas).
#[derive(Debug, Clone, Default)]
pub struct DeemphasisFilter {
    state: f32,
    alpha: f32,
}

impl DeemphasisFilter {
    pub fn configure(&mut self, sample_rate: f32, tau_seconds: f32) {
        if tau_seconds <= 1e-7 {
            self.alpha = 1.0;
        } else {
            let dt = 1.0 / sample_rate.max(1000.0);
            self.alpha = (dt / (tau_seconds + dt)).clamp(0.001, 1.0);
        }
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        self.state += self.alpha * (x - self.state);
        self.state
    }
}

/// High-pass DC blocker (`y[n] = x[n] - x[n-1] + R * y[n-1]`).
#[derive(Debug, Clone)]
pub struct DcBlocker {
    prev_x: f32,
    prev_y: f32,
    pole: f32,
}

impl Default for DcBlocker {
    fn default() -> Self {
        Self {
            prev_x: 0.0,
            prev_y: 0.0,
            pole: 0.995,
        }
    }
}

impl DcBlocker {
    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let y = x - self.prev_x + self.pole * self.prev_y;
        self.prev_x = x;
        self.prev_y = y;
        y
    }
}

/// Fractional stereo resampler converting arbitrary IF sample rate to 48 kHz audio output.
#[derive(Debug, Clone, Default)]
pub struct FractionalStereoResampler {
    phase: f64,
    prev_l: f32,
    prev_r: f32,
}

impl FractionalStereoResampler {
    pub fn process(
        &mut self,
        in_sr: f32,
        out_sr: f32,
        in_l: &[f32],
        in_r: &[f32],
        out_l: &mut Vec<f32>,
        out_r: &mut Vec<f32>,
    ) {
        out_l.clear();
        out_r.clear();
        let n = in_l.len().min(in_r.len());
        if n == 0 {
            return;
        }
        let step = (in_sr.max(1.0) as f64) / (out_sr.max(1.0) as f64);
        let est = ((n as f64 / step) as usize) + 4;
        out_l.reserve(est);
        out_r.reserve(est);

        while self.phase < n as f64 {
            let idx = self.phase.floor() as isize;
            let frac = (self.phase - idx as f64) as f32;
            let (l0, r0) = if idx <= 0 {
                (self.prev_l, self.prev_r)
            } else {
                let u = (idx as usize - 1).min(n - 1);
                (in_l[u], in_r[u])
            };
            let u1 = (idx.max(0) as usize).min(n - 1);
            let l1 = in_l[u1];
            let r1 = in_r[u1];

            out_l.push(l0 + (l1 - l0) * frac);
            out_r.push(r0 + (r1 - r0) * frac);
            self.phase += step;
        }
        self.phase -= n as f64;
        if self.phase < 0.0 {
            self.phase = 0.0;
        }
        self.prev_l = in_l[n - 1];
        self.prev_r = in_r[n - 1];
    }
}
