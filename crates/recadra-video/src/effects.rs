//! Video filters of a source.

use recadra_core::Result;
use recadra_scenes::FilterKind;
use recadra_scenes::filter::{ChromaKey, ColorCorrection};

use crate::device::Gpu;
use crate::renderer::{Params, Pass, Renderer, matrix_params, params};
use crate::texture::{Picture, Texture, TextureFormat, reuse};

/// Runs the filters of one source. Two textures are used in turn, so a chain of
/// any length needs no more memory than two filters.
#[derive(Default)]
pub struct EffectChain {
    textures: [Option<Texture>; 2],
}

impl EffectChain {
    /// Applies the video filters among `filters` in order. Audio filters are
    /// ignored. Without video filters the picture is returned unchanged.
    pub fn apply<'a>(
        &mut self,
        gpu: &Gpu,
        renderer: &Renderer,
        picture: &Picture,
        filters: impl Iterator<Item = &'a FilterKind>,
    ) -> Result<Picture> {
        let mut current = picture.clone();
        let mut next = 0;
        for filter in filters {
            let Some((pass, values, keeps_opaque)) = pass_for(filter) else {
                continue;
            };
            let target = reuse(
                &mut self.textures[next],
                gpu,
                current.size,
                TextureFormat::Bgra,
            )?;
            let mut values = values;
            // Some capture methods leave meaningless alpha values in opaque pictures.
            values[7][0] = current.opaque as u8 as f32;
            renderer.run_pass(gpu, pass, target, [Some(&current.view), None], &values)?;
            current = Picture {
                uniform: current.uniform,
                ..target.picture(current.opaque && keeps_opaque)
            };
            next = 1 - next;
        }
        Ok(current)
    }
}

/// Shader, constants and whether opaque pictures stay opaque.
fn pass_for(filter: &FilterKind) -> Option<(Pass, Params, bool)> {
    match filter {
        FilterKind::ColorCorrection(f) => {
            Some((Pass::ColorCorrection, color_correction(f), f.opacity >= 1.0))
        }
        FilterKind::ChromaKey(f) => Some((Pass::ChromaKey, chroma_key(f), false)),
        FilterKind::Sharpen(f) => Some((Pass::Sharpen, params(&[[f.amount, 0.0, 0.0, 0.0]]), true)),
        _ => None,
    }
}

type Mat3 = [[f32; 3]; 3];

fn mul(a: &Mat3, b: &Mat3) -> Mat3 {
    std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|k| a[r][k] * b[k][c]).sum()))
}

const LUMA: [f32; 3] = [0.2126, 0.7152, 0.0722];

fn color_correction(f: &ColorCorrection) -> Params {
    // Contrast scales around mid grey, brightness shifts the result.
    let contrast = if f.contrast >= 0.0 {
        1.0 + f.contrast * 3.0
    } else {
        1.0 + f.contrast
    };
    let offset = f.brightness + 0.5 - 0.5 * contrast;

    let s = 1.0 + f.saturation;
    let saturation: Mat3 = std::array::from_fn(|r| {
        std::array::from_fn(|c| LUMA[c] * (1.0 - s) + if r == c { s } else { 0.0 })
    });

    // Rotation around the grey axis, which leaves greys unchanged.
    let (sin, cos) = f.hue.to_radians().sin_cos();
    let (a, b) = ((1.0 - cos) / 3.0, sin / 3f32.sqrt());
    let hue: Mat3 = [
        [cos + a, a - b, a + b],
        [a + b, cos + a, a - b],
        [a - b, a + b, cos + a],
    ];

    let color = mul(&hue, &saturation);
    // Greys pass the color part unchanged, so the offset can be added at the end.
    let rows = color.map(|r| [r[0] * contrast, r[1] * contrast, r[2] * contrast, offset]);
    let gamma = if f.gamma >= 0.0 {
        1.0 / (1.0 + f.gamma)
    } else {
        1.0 - f.gamma
    };
    matrix_params(&rows, [gamma, f.opacity, 0.0, 0.0])
}

fn chroma_key(f: &ChromaKey) -> Params {
    let [r, g, b, _] = f.color.to_f32();
    let y = r * LUMA[0] + g * LUMA[1] + b * LUMA[2];
    let (cb, cr) = ((b - y) / 1.8556, (r - y) / 1.5748);
    params(&[
        [cb, cr, f.similarity, f.smoothness],
        [f.spill, 0.0, 0.0, 0.0],
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(p: &Params, rgb: [f32; 3]) -> [f32; 3] {
        let c = rgb.map(|v| v.powf(p[3][0]));
        std::array::from_fn(|i| p[i][0] * c[0] + p[i][1] * c[1] + p[i][2] * c[2] + p[i][3])
    }

    fn near(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.01)
    }

    #[test]
    fn neutral_settings_change_nothing() {
        let p = color_correction(&ColorCorrection::default());
        assert!(near(apply(&p, [0.2, 0.5, 0.9]), [0.2, 0.5, 0.9]));
        assert_eq!(p[3][1], 1.0);
    }

    #[test]
    fn each_control_does_what_it_says() {
        let grey = color_correction(&ColorCorrection {
            saturation: -1.0,
            ..Default::default()
        });
        let [r, g, b] = apply(&grey, [1.0, 0.0, 0.0]);
        assert!((r - g).abs() < 1e-4 && (g - b).abs() < 1e-4);

        let bright = color_correction(&ColorCorrection {
            brightness: 0.1,
            ..Default::default()
        });
        assert!(near(apply(&bright, [0.5; 3]), [0.6; 3]));

        let contrast = color_correction(&ColorCorrection {
            contrast: 0.5,
            ..Default::default()
        });
        assert!(near(apply(&contrast, [0.5; 3]), [0.5; 3]));
        assert!(apply(&contrast, [0.6; 3])[0] > 0.7);

        // A third of a turn moves red to green.
        let hue = color_correction(&ColorCorrection {
            hue: 120.0,
            ..Default::default()
        });
        assert!(near(apply(&hue, [1.0, 0.0, 0.0]), [0.0, 1.0, 0.0]));

        let light = color_correction(&ColorCorrection {
            gamma: 1.0,
            ..Default::default()
        });
        assert!(near(apply(&light, [0.25; 3]), [0.5; 3]));
    }
}
