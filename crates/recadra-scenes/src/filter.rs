//! Video and audio filters. This module defines parameters and their limits. The
//! processing itself lives in `recadra-video` and `recadra-audio`.

use std::collections::BTreeMap;

use recadra_core::{Error, FilterId, Result, Rgba};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Filter {
    pub id: FilterId,
    pub name: String,
    pub enabled: bool,
    #[serde(flatten)]
    pub kind: FilterKind,
}

/// Which signal a filter works on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum FilterTarget {
    Video,
    Audio,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", content = "settings", rename_all = "snake_case")]
#[ts(export)]
pub enum FilterKind {
    ColorCorrection(ColorCorrection),
    ChromaKey(ChromaKey),
    Sharpen(Sharpen),
    Gain(Gain),
    NoiseSuppression(NoiseSuppression),
    NoiseGate(NoiseGate),
    Compressor(Compressor),
    Expander(Expander),
    Limiter(Limiter),
    HighPass(HighPass),
    Plugin(PluginFilter),
}

macro_rules! settings {
    ($(#[$doc:meta])* $name:ident { $($(#[$fdoc:meta])* $field:ident: $ty:ty = $default:expr),* $(,)? }) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
        #[serde(default)]
        #[ts(export)]
        pub struct $name { $($(#[$fdoc])* pub $field: $ty),* }

        impl Default for $name {
            fn default() -> Self { Self { $($field: $default),* } }
        }
    };
}

settings!(/// Picture adjustments. Zero leaves each property unchanged.
ColorCorrection {
    /// -1 to 1, added to every channel.
    brightness: f32 = 0.0,
    /// -1 to 1.
    contrast: f32 = 0.0,
    /// -1 (greyscale) to 2.
    saturation: f32 = 0.0,
    /// -2 to 2. Positive values lighten the midtones.
    gamma: f32 = 0.0,
    /// Degrees, -180 to 180.
    hue: f32 = 0.0,
    /// 0 to 1.
    opacity: f32 = 1.0,
});

settings!(/// Makes a background color transparent.
ChromaKey {
    color: Rgba = Rgba::rgb(0, 255, 0),
    /// How close a color must be to the key, 0.01 to 1.
    similarity: f32 = 0.4,
    /// Softness of the edge, 0 to 1.
    smoothness: f32 = 0.08,
    /// Removes the key color's reflection from the subject, 0 to 1.
    spill: f32 = 0.1,
});

settings!(/// Enhances edges.
Sharpen {
    /// 0 to 1.
    amount: f32 = 0.2,
});

settings!(Gain { db: f32 = 0.0 });

settings!(/// Speech denoising with a small recurrent neural network (RNNoise).
NoiseSuppression {
    /// 0 keeps the original signal, 1 uses only the processed one.
    strength: f32 = 1.0,
});

settings!(/// Silences the signal while it stays below a threshold.
NoiseGate {
    open_db: f32 = -38.0,
    /// Must not be above `open_db`. The gap avoids chattering.
    close_db: f32 = -44.0,
    attack_ms: f32 = 5.0,
    hold_ms: f32 = 200.0,
    release_ms: f32 = 150.0,
});

settings!(/// Reduces the level above a threshold.
Compressor {
    ratio: f32 = 4.0,
    threshold_db: f32 = -18.0,
    attack_ms: f32 = 6.0,
    release_ms: f32 = 60.0,
    output_gain_db: f32 = 0.0,
});

settings!(/// Reduces the level below a threshold.
Expander {
    ratio: f32 = 2.0,
    threshold_db: f32 = -40.0,
    attack_ms: f32 = 10.0,
    release_ms: f32 = 50.0,
    output_gain_db: f32 = 0.0,
});

settings!(/// Keeps peaks below a ceiling.
Limiter {
    threshold_db: f32 = -6.0,
    release_ms: f32 = 60.0,
});

settings!(/// Removes low rumble below a frequency.
HighPass {
    frequency_hz: f32 = 80.0,
});

settings!(/// An audio filter provided by an installed plugin.
PluginFilter {
    plugin_id: String = String::new(),
    params: BTreeMap<String, f32> = BTreeMap::new(),
});

fn range(value: f32, min: f32, max: f32, what: &str) -> Result<()> {
    if value.is_finite() && (min..=max).contains(&value) {
        Ok(())
    } else {
        Err(Error::invalid(format!(
            "{what} must be between {min} and {max}."
        )))
    }
}

impl FilterKind {
    pub fn target(&self) -> FilterTarget {
        match self {
            Self::ColorCorrection(_) | Self::ChromaKey(_) | Self::Sharpen(_) => FilterTarget::Video,
            _ => FilterTarget::Audio,
        }
    }

    pub fn default_name(&self) -> &'static str {
        match self {
            Self::ColorCorrection(_) => "Color correction",
            Self::ChromaKey(_) => "Chroma key",
            Self::Sharpen(_) => "Sharpen",
            Self::Gain(_) => "Gain",
            Self::NoiseSuppression(_) => "Noise suppression",
            Self::NoiseGate(_) => "Noise gate",
            Self::Compressor(_) => "Compressor",
            Self::Expander(_) => "Expander",
            Self::Limiter(_) => "Limiter",
            Self::HighPass(_) => "High-pass",
            Self::Plugin(_) => "Plugin",
        }
    }

    /// True when both have the same type, regardless of settings.
    pub fn same_type(&self, other: &FilterKind) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }

    pub fn validate(&self) -> Result<()> {
        match self {
            Self::ColorCorrection(f) => {
                range(f.brightness, -1.0, 1.0, "Brightness")?;
                range(f.contrast, -1.0, 1.0, "Contrast")?;
                range(f.saturation, -1.0, 2.0, "Saturation")?;
                range(f.gamma, -2.0, 2.0, "Gamma")?;
                range(f.hue, -180.0, 180.0, "Hue")?;
                range(f.opacity, 0.0, 1.0, "Opacity")
            }
            Self::ChromaKey(f) => {
                range(f.similarity, 0.01, 1.0, "Similarity")?;
                range(f.smoothness, 0.0, 1.0, "Smoothness")?;
                range(f.spill, 0.0, 1.0, "Spill reduction")
            }
            Self::Sharpen(f) => range(f.amount, 0.0, 1.0, "Sharpness"),
            Self::Gain(f) => range(f.db, -30.0, 30.0, "Gain"),
            Self::NoiseSuppression(f) => range(f.strength, 0.0, 1.0, "Strength"),
            Self::NoiseGate(f) => {
                range(f.open_db, -96.0, 0.0, "The open threshold")?;
                range(f.close_db, -96.0, 0.0, "The close threshold")?;
                if f.close_db > f.open_db {
                    return Err(Error::invalid(
                        "The close threshold must not be above the open threshold.",
                    ));
                }
                range(f.attack_ms, 0.1, 1000.0, "Attack")?;
                range(f.hold_ms, 0.0, 5000.0, "Hold")?;
                range(f.release_ms, 1.0, 5000.0, "Release")
            }
            Self::Compressor(f) => {
                range(f.ratio, 1.0, 32.0, "The ratio")?;
                range(f.threshold_db, -60.0, 0.0, "The threshold")?;
                range(f.attack_ms, 0.1, 500.0, "Attack")?;
                range(f.release_ms, 1.0, 2000.0, "Release")?;
                range(f.output_gain_db, -32.0, 32.0, "The output gain")
            }
            Self::Expander(f) => {
                range(f.ratio, 1.0, 20.0, "The ratio")?;
                range(f.threshold_db, -60.0, 0.0, "The threshold")?;
                range(f.attack_ms, 0.1, 500.0, "Attack")?;
                range(f.release_ms, 1.0, 2000.0, "Release")?;
                range(f.output_gain_db, -32.0, 32.0, "The output gain")
            }
            Self::Limiter(f) => {
                range(f.threshold_db, -60.0, 0.0, "The threshold")?;
                range(f.release_ms, 1.0, 1000.0, "Release")
            }
            Self::HighPass(f) => range(f.frequency_hz, 20.0, 1000.0, "The frequency"),
            Self::Plugin(f) => {
                if f.params.len() > 64 {
                    return Err(Error::invalid(
                        "A plugin filter can have at most 64 settings.",
                    ));
                }
                if f.params.values().any(|v| !v.is_finite()) {
                    return Err(Error::invalid("A plugin setting is not a valid number."));
                }
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid() {
        let all = [
            FilterKind::ColorCorrection(Default::default()),
            FilterKind::ChromaKey(Default::default()),
            FilterKind::Sharpen(Default::default()),
            FilterKind::Gain(Default::default()),
            FilterKind::NoiseSuppression(Default::default()),
            FilterKind::NoiseGate(Default::default()),
            FilterKind::Compressor(Default::default()),
            FilterKind::Expander(Default::default()),
            FilterKind::Limiter(Default::default()),
            FilterKind::HighPass(Default::default()),
            FilterKind::Plugin(Default::default()),
        ];
        for kind in all {
            kind.validate()
                .unwrap_or_else(|e| panic!("{}: {e}", kind.default_name()));
        }
    }

    #[test]
    fn gate_thresholds_must_be_ordered() {
        let gate = NoiseGate {
            open_db: -50.0,
            close_db: -40.0,
            ..Default::default()
        };
        assert!(FilterKind::NoiseGate(gate).validate().is_err());
    }

    #[test]
    fn out_of_range_values_are_rejected() {
        assert!(FilterKind::Gain(Gain { db: 99.0 }).validate().is_err());
        assert!(FilterKind::Gain(Gain { db: f32::NAN }).validate().is_err());
        assert!(
            FilterKind::HighPass(HighPass { frequency_hz: 1.0 })
                .validate()
                .is_err()
        );
    }
}
