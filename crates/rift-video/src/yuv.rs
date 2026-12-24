//! Conversion matrices between RGB and YUV.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum YuvSpace {
    #[default]
    Bt709,
    Bt601,
}

/// How YUV values are stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct YuvFormat {
    pub space: YuvSpace,
    /// False for the usual range of 16 to 235.
    pub full_range: bool,
}

/// Three rows with the offset in the last column.
pub type Matrix3x4 = [[f32; 4]; 3];

impl YuvFormat {
    fn weights(self) -> (f32, f32, f32) {
        let (r, b) = match self.space {
            YuvSpace::Bt709 => (0.2126, 0.0722),
            YuvSpace::Bt601 => (0.299, 0.114),
        };
        (r, 1.0 - r - b, b)
    }

    /// Scale and offset of luma, then scale of chroma. Chroma is centred on 128.
    fn levels(self) -> (f32, f32, f32) {
        if self.full_range {
            (1.0, 0.0, 1.0)
        } else {
            (219.0 / 255.0, 16.0 / 255.0, 224.0 / 255.0)
        }
    }

    pub fn from_rgb(self) -> Matrix3x4 {
        let (r, g, b) = self.weights();
        let (ys, yo, cs) = self.levels();
        let (cb, cr) = (cs / (2.0 * (1.0 - b)), cs / (2.0 * (1.0 - r)));
        const MID: f32 = 128.0 / 255.0;
        [
            [r * ys, g * ys, b * ys, yo],
            [-r * cb, -g * cb, (1.0 - b) * cb, MID],
            [(1.0 - r) * cr, -g * cr, -b * cr, MID],
        ]
    }

    pub fn to_rgb(self) -> Matrix3x4 {
        let (r, g, b) = self.weights();
        let (ys, yo, cs) = self.levels();
        let y = 1.0 / ys;
        let (u, v) = (2.0 * (1.0 - b) / cs, 2.0 * (1.0 - r) / cs);
        const MID: f32 = 128.0 / 255.0;
        let row = |cu: f32, cv: f32| [y, cu, cv, -yo * y - (cu + cv) * MID];
        [row(0.0, v), row(-u * b / g, -v * r / g), row(u, 0.0)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mul(m: &Matrix3x4, v: [f32; 3]) -> [f32; 3] {
        m.map(|r| r[0] * v[0] + r[1] * v[1] + r[2] * v[2] + r[3])
    }

    const ALL: [YuvFormat; 4] = [
        YuvFormat {
            space: YuvSpace::Bt709,
            full_range: false,
        },
        YuvFormat {
            space: YuvSpace::Bt709,
            full_range: true,
        },
        YuvFormat {
            space: YuvSpace::Bt601,
            full_range: false,
        },
        YuvFormat {
            space: YuvSpace::Bt601,
            full_range: true,
        },
    ];

    #[test]
    fn there_and_back_again() {
        for format in ALL {
            for rgb in [
                [0.0, 0.0, 0.0],
                [1.0, 1.0, 1.0],
                [1.0, 0.0, 0.0],
                [0.2, 0.7, 0.4],
            ] {
                let back = mul(&format.to_rgb(), mul(&format.from_rgb(), rgb));
                for (a, b) in rgb.iter().zip(back) {
                    assert!((a - b).abs() < 1e-4, "{format:?} {rgb:?} {back:?}");
                }
            }
        }
    }

    #[test]
    fn reference_values_match_the_standard() {
        // BT.709 limited range: white is 235/128/128 and pure red is 63/102/240.
        let m = YuvFormat::default().from_rgb();
        let to_bytes = |v: [f32; 3]| v.map(|c| (c * 255.0).round() as i32);
        assert_eq!(to_bytes(mul(&m, [1.0; 3])), [235, 128, 128]);
        assert_eq!(to_bytes(mul(&m, [0.0; 3])), [16, 128, 128]);
        assert_eq!(to_bytes(mul(&m, [1.0, 0.0, 0.0])), [63, 102, 240]);
    }
}
