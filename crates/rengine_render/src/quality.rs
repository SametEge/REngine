//! Picture quality of one viewport.

/// Smallest and largest share of the viewport's width that the scene is drawn at.
pub const SCALE: std::ops::RangeInclusive<u8> = 50..=100;

/// Resolution of the sun's shadow map.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Shadows {
    /// No sun shadows. The shadow pass is skipped.
    Off,
    /// 1024 texels per side.
    Low,
    /// 2048 texels per side.
    #[default]
    Medium,
    /// 4096 texels per side.
    High,
}

impl Shadows {
    /// Texels per side, or none without shadows.
    pub const fn side(self) -> Option<u32> {
        match self {
            Self::Off => None,
            Self::Low => Some(1024),
            Self::Medium => Some(2048),
            Self::High => Some(4096),
        }
    }
}

/// How a smaller scene picture is enlarged to the size of the viewport.
///
/// This is the connection point for further techniques. The two that exist read nothing but
/// the finished colors, so they work on every card. NVIDIA DLSS, AMD FSR 2 and later and the
/// temporal scaler of Apple MetalFX also need depth, motion vectors and a camera that moves by
/// parts of a pixel, which the scene pass does not produce. DLSS comes in a closed SDK with a
/// license that everybody has to accept personally, so REngine cannot contain it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Upscaler {
    /// Plain bilinear filtering.
    Bilinear,
    /// Spatial upscaling and sharpening after AMD FidelityFX Super Resolution 1.
    #[default]
    Fsr1,
}

/// Settings that trade picture quality for speed and memory.
///
/// The default draws the same picture as a renderer without any settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Quality {
    /// Percentage of the viewport's width and height that the scene is drawn at.
    pub scale: u8,
    /// Filter for a scale below 100.
    pub upscaler: Upscaler,
    /// Strength of the sharpening after [`Upscaler::Fsr1`] as a percentage.
    pub sharpness: u8,
    /// Samples per pixel along edges: 1, 2, 4 or 8.
    ///
    /// Every device supports 1 and 4. See [`crate::gpu::Abilities::samples`] for the others.
    pub samples: u32,
    /// Sun shadows.
    pub shadows: Shadows,
}

impl Default for Quality {
    fn default() -> Self {
        Self::STANDARD
    }
}

impl Quality {
    /// The default, for constants that change only a part of it.
    pub const STANDARD: Self = Self {
        scale: 100,
        upscaler: Upscaler::Fsr1,
        sharpness: 90,
        samples: 4,
        shadows: Shadows::Medium,
    };

    /// The nearest settings that a device with these sample counts can draw.
    #[must_use]
    pub fn fit(self, samples: &[u32]) -> Self {
        Self {
            scale: self.scale.clamp(*SCALE.start(), *SCALE.end()),
            sharpness: self.sharpness.min(100),
            samples: samples
                .iter()
                .copied()
                .filter(|&count| count <= self.samples)
                .max()
                .unwrap_or(1),
            ..self
        }
    }

    /// Size of the scene picture for a viewport of `size` pixels.
    pub fn inner(&self, size: [u32; 2]) -> [u32; 2] {
        let scale = u64::from(self.scale.clamp(*SCALE.start(), *SCALE.end()));
        size.map(|side| {
            let side = (u64::from(side) * scale).div_ceil(100);
            u32::try_from(side).unwrap_or(u32::MAX).max(1)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scaled_pictures_stay_within_the_viewport() {
        let quality = |scale| Quality {
            scale,
            ..Quality::default()
        };
        assert_eq!(quality(100).inner([1601, 899]), [1601, 899]);
        assert_eq!(quality(50).inner([1601, 899]), [801, 450]);
        assert_eq!(quality(67).inner([1600, 900]), [1072, 603]);
        assert_eq!(quality(50).inner([1, 1]), [1, 1]);
        // A damaged settings file cannot ask for an empty or an enormous picture.
        assert_eq!(quality(0).inner([800, 600]), [400, 300]);
        assert_eq!(quality(255).inner([800, 600]), [800, 600]);
        assert_eq!(quality(100).inner([u32::MAX; 2]), [u32::MAX; 2]);
    }

    #[test]
    fn unsupported_sample_counts_fall_to_the_next_lower_one() {
        let samples = |wanted, supported: &[u32]| {
            Quality {
                samples: wanted,
                ..Quality::default()
            }
            .fit(supported)
            .samples
        };
        assert_eq!(samples(8, &[1, 2, 4, 8]), 8);
        assert_eq!(samples(8, &[1, 4]), 4);
        assert_eq!(samples(2, &[1, 4]), 1);
        assert_eq!(samples(0, &[1, 4]), 1);
        assert_eq!(samples(4, &[]), 1);
    }
}
