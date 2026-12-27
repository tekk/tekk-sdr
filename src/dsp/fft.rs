use std::f32::consts::PI;
use std::sync::Arc;

use num_complex::Complex32;
use rustfft::{Fft, FftPlanner};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum FftWindow {
    #[default]
    BlackmanHarris,
    Hann,
    Hamming,
    FlatTop,
    Rectangular,
}

impl FftWindow {
    pub const ALL: [FftWindow; 5] = [
        FftWindow::BlackmanHarris,
        FftWindow::Hann,
        FftWindow::Hamming,
        FftWindow::FlatTop,
        FftWindow::Rectangular,
    ];

    pub fn label(self) -> &'static str {
        match self {
            FftWindow::BlackmanHarris => "Blackman-Harris",
            FftWindow::Hann => "Hann",
            FftWindow::Hamming => "Hamming",
            FftWindow::FlatTop => "Flat-Top",
            FftWindow::Rectangular => "Rectangular",
        }
    }

    pub fn build_coeffs(self, size: usize) -> (Vec<f32>, f32) {
        let n = size.max(2);
        let denom = (n - 1) as f32;
        let mut w = Vec::with_capacity(n);
        let mut sum = 0.0f32;
        for i in 0..n {
            let p = 2.0 * PI * (i as f32) / denom;
            let val = match self {
                // 4-term Blackman-Harris (-92 dB sidelobes, SDR++ default)
                FftWindow::BlackmanHarris => {
                    0.35875 - 0.48829 * p.cos() + 0.14128 * (2.0 * p).cos()
                        - 0.01168 * (3.0 * p).cos()
                }
                FftWindow::Hann => 0.5 * (1.0 - p.cos()),
                FftWindow::Hamming => 0.54 - 0.46 * p.cos(),
                FftWindow::FlatTop => {
                    0.21557895 - 0.41663158 * p.cos() + 0.277263158 * (2.0 * p).cos()
                        - 0.083578947 * (3.0 * p).cos()
                        + 0.006947368 * (4.0 * p).cos()
                }
                FftWindow::Rectangular => 1.0,
            };
            w.push(val);
            sum += val;
        }
        (w, sum.max(1.0))
    }
}

pub struct SpectrumEngine {
    planner: FftPlanner<f32>,
    fft: Arc<dyn Fft<f32>>,
    fft_size: usize,
    window_kind: FftWindow,
    window: Vec<f32>,
    inv_window_sum: f32,
    scratch_buf: Vec<Complex32>,
    work_buf: Vec<Complex32>,
    pub power_db: Vec<f32>,
    pub peak_db: Vec<f32>,
    pub raw_waterfall_db: Vec<f32>,
    initialized: bool,
}

impl Default for SpectrumEngine {
    fn default() -> Self {
        Self::new(8192, FftWindow::BlackmanHarris)
    }
}

impl SpectrumEngine {
    pub const SIZES: [usize; 7] = [1024, 2048, 4096, 8192, 16384, 32768, 65536];

    pub fn new(fft_size: usize, window_kind: FftWindow) -> Self {
        let size = fft_size.next_power_of_two().clamp(1024, 65536);
        let mut planner = FftPlanner::new();
        let fft = planner.plan_fft_forward(size);
        let (window, w_sum) = window_kind.build_coeffs(size);
        let scratch_len = fft.get_inplace_scratch_len();
        Self {
            planner,
            fft,
            fft_size: size,
            window_kind,
            window,
            inv_window_sum: 1.0 / w_sum,
            scratch_buf: vec![Complex32::new(0.0, 0.0); scratch_len],
            work_buf: vec![Complex32::new(0.0, 0.0); size],
            power_db: vec![-115.0; size],
            peak_db: vec![-115.0; size],
            raw_waterfall_db: vec![-115.0; size],
            initialized: false,
        }
    }

    pub fn fft_size(&self) -> usize {
        self.fft_size
    }

    pub fn configure(&mut self, fft_size: usize, window_kind: FftWindow) {
        let size = fft_size.next_power_of_two().clamp(1024, 65536);
        if size == self.fft_size && window_kind == self.window_kind {
            return;
        }
        self.fft_size = size;
        self.window_kind = window_kind;
        self.fft = self.planner.plan_fft_forward(size);
        let (window, w_sum) = window_kind.build_coeffs(size);
        self.window = window;
        self.inv_window_sum = 1.0 / w_sum;
        self.scratch_buf
            .resize(self.fft.get_inplace_scratch_len(), Complex32::new(0.0, 0.0));
        self.work_buf.resize(size, Complex32::new(0.0, 0.0));
        self.power_db.assign_or_resize(size, -115.0);
        self.peak_db.assign_or_resize(size, -115.0);
        self.raw_waterfall_db.assign_or_resize(size, -115.0);
        self.initialized = false;
    }

    pub fn reset_peaks(&mut self) {
        self.peak_db.copy_from_slice(&self.power_db);
    }

    pub fn compute(
        &mut self,
        samples: &[Complex32],
        smoothing: f32,
        dc_spike_removal: bool,
        peak_hold: bool,
    ) -> bool {
        let n = self.fft_size;
        if samples.len() < n {
            return false;
        }
        let tail = &samples[samples.len() - n..];

        let dc = if dc_spike_removal {
            let mut sum = Complex32::new(0.0, 0.0);
            for &s in tail {
                sum += s;
            }
            sum / (n as f32)
        } else {
            Complex32::new(0.0, 0.0)
        };

        for ((dst, &src), &w) in self.work_buf.iter_mut().zip(tail.iter()).zip(self.window.iter()) {
            *dst = (src - dc) * w;
        }

        self.fft
            .process_with_scratch(&mut self.work_buf, &mut self.scratch_buf);

        let half = n / 2;
        let alpha = smoothing.clamp(0.0, 0.96);
        let one_minus_alpha = 1.0 - alpha;
        let norm = self.inv_window_sum;

        for i in 0..n {
            // FFT shift: [half..n] -> [0..half], [0..half] -> [half..n]
            let src_idx = if i < half { i + half } else { i - half };
            let c = self.work_buf[src_idx];
            let mag = ((c.re * c.re + c.im * c.im).sqrt() * norm).max(1e-7);
            let db = (20.0 * mag.log10()).clamp(-150.0, 20.0);
            self.raw_waterfall_db[i] = db;

            if !self.initialized {
                self.power_db[i] = db;
                self.peak_db[i] = db;
            } else {
                let sm = self.power_db[i] * alpha + db * one_minus_alpha;
                self.power_db[i] = sm;
                if peak_hold {
                    self.peak_db[i] = self.peak_db[i].max(sm);
                } else {
                    self.peak_db[i] = sm;
                }
            }
        }

        if dc_spike_removal && n >= 16 {
            let left = self.power_db[half - 2];
            let right = self.power_db[half + 2];
            self.power_db[half - 1] = 0.75 * left + 0.25 * right;
            self.power_db[half] = 0.50 * (left + right);
            self.power_db[half + 1] = 0.25 * left + 0.75 * right;

            let wl = self.raw_waterfall_db[half - 2];
            let wr = self.raw_waterfall_db[half + 2];
            self.raw_waterfall_db[half - 1] = 0.75 * wl + 0.25 * wr;
            self.raw_waterfall_db[half] = 0.50 * (wl + wr);
            self.raw_waterfall_db[half + 1] = 0.25 * wl + 0.75 * wr;
        }

        self.initialized = true;
        true
    }

    /// Estimates VFO passband SNR (peak signal in passband minus median/adjacent noise floor).
    pub fn estimate_vfo_snr_db(
        &self,
        vfo_offset_hz: f64,
        bandwidth_hz: f32,
        sample_rate_hz: f64,
    ) -> f32 {
        let n = self.power_db.len();
        if n < 32 || sample_rate_hz <= 1.0 {
            return 0.0;
        }
        let hz_per_bin = sample_rate_hz / n as f64;
        let center_bin = ((n as f64 * 0.5) + (vfo_offset_hz / hz_per_bin)).round() as isize;
        let half_bw_bins = ((bandwidth_hz as f64 * 0.5) / hz_per_bin).ceil() as isize;
        let half_bw_bins = half_bw_bins.max(2);

        let b0 = (center_bin - half_bw_bins).clamp(0, n as isize - 1) as usize;
        let b1 = (center_bin + half_bw_bins).clamp(0, n as isize - 1) as usize;
        if b0 >= b1 {
            return 0.0;
        }

        let mut peak = -150.0f32;
        for &v in &self.power_db[b0..=b1] {
            peak = peak.max(v);
        }

        // Sample noise floor from guard regions flanking the VFO passband
        let guard = (half_bw_bins * 2).max(8);
        let nl0 = (center_bin - half_bw_bins - guard).clamp(0, n as isize - 1) as usize;
        let nl1 = (center_bin - half_bw_bins - 2).clamp(0, n as isize - 1) as usize;
        let nr0 = (center_bin + half_bw_bins + 2).clamp(0, n as isize - 1) as usize;
        let nr1 = (center_bin + half_bw_bins + guard).clamp(0, n as isize - 1) as usize;

        let mut noise_sum = 0.0f32;
        let mut noise_cnt = 0usize;
        if nl1 > nl0 {
            for &v in &self.power_db[nl0..=nl1] {
                noise_sum += v;
                noise_cnt += 1;
            }
        }
        if nr1 > nr0 {
            for &v in &self.power_db[nr0..=nr1] {
                noise_sum += v;
                noise_cnt += 1;
            }
        }

        let noise_floor = if noise_cnt > 0 {
            noise_sum / noise_cnt as f32
        } else {
            -105.0
        };
        (peak - noise_floor).clamp(0.0, 80.0)
    }
}

trait VecFillExt {
    fn assign_or_resize(&mut self, len: usize, val: f32);
}

impl VecFillExt for Vec<f32> {
    fn assign_or_resize(&mut self, len: usize, val: f32) {
        self.clear();
        self.resize(len, val);
    }
}
