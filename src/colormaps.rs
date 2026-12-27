use egui::Color32;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ColorMap {
    #[default]
    Classic,
    Turbo,
    Viridis,
    Inferno,
    Greyscale,
}

impl ColorMap {
    pub const ALL: [ColorMap; 5] = [
        ColorMap::Classic,
        ColorMap::Turbo,
        ColorMap::Viridis,
        ColorMap::Inferno,
        ColorMap::Greyscale,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ColorMap::Classic => "Classic (SDR++)",
            ColorMap::Turbo => "Turbo",
            ColorMap::Viridis => "Viridis",
            ColorMap::Inferno => "Inferno",
            ColorMap::Greyscale => "Greyscale",
        }
    }

    pub fn build_lut(self) -> [Color32; 256] {
        let stops: &[(f32, [u8; 3])] = match self {
            // Authentic SDR++ Classic waterfall color stops
            ColorMap::Classic => &[
                (0.00, [0, 0, 22]),
                (0.14, [0, 0, 68]),
                (0.28, [0, 65, 190]),
                (0.42, [0, 195, 255]),
                (0.56, [30, 240, 100]),
                (0.70, [245, 245, 20]),
                (0.84, [255, 125, 0]),
                (0.94, [255, 20, 10]),
                (1.00, [255, 255, 255]),
            ],
            ColorMap::Turbo => &[
                (0.00, [48, 18, 59]),
                (0.16, [70, 107, 227]),
                (0.33, [40, 188, 235]),
                (0.50, [109, 254, 98]),
                (0.66, [226, 220, 56]),
                (0.83, [246, 110, 26]),
                (1.00, [122, 4, 3]),
            ],
            ColorMap::Viridis => &[
                (0.00, [68, 1, 84]),
                (0.25, [59, 82, 139]),
                (0.50, [33, 145, 140]),
                (0.75, [94, 201, 98]),
                (1.00, [253, 231, 37]),
            ],
            ColorMap::Inferno => &[
                (0.00, [0, 0, 4]),
                (0.25, [87, 16, 110]),
                (0.50, [188, 55, 84]),
                (0.75, [249, 142, 9]),
                (1.00, [252, 255, 164]),
            ],
            ColorMap::Greyscale => &[
                (0.00, [6, 8, 10]),
                (1.00, [250, 252, 255]),
            ],
        };

        let mut lut = [Color32::BLACK; 256];
        for (i, slot) in lut.iter_mut().enumerate() {
            let t = i as f32 / 255.0;
            let mut c = stops[stops.len() - 1].1;
            for w in stops.windows(2) {
                let (t0, c0) = w[0];
                let (t1, c1) = w[1];
                if t >= t0 && t <= t1 {
                    let u = ((t - t0) / (t1 - t0).max(1e-6)).clamp(0.0, 1.0);
                    let r = (c0[0] as f32 + (c1[0] as f32 - c0[0] as f32) * u).round() as u8;
                    let g = (c0[1] as f32 + (c1[1] as f32 - c0[1] as f32) * u).round() as u8;
                    let b = (c0[2] as f32 + (c1[2] as f32 - c0[2] as f32) * u).round() as u8;
                    c = [r, g, b];
                    break;
                }
            }
            *slot = Color32::from_rgb(c[0], c[1], c[2]);
        }
        lut
    }
}
