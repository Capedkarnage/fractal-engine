// SPDX-License-Identifier: MPL-2.0
/// Anti-aliasing technique used by the renderer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum AntiAliasing {
    /// Render without an anti-aliasing pass.
    #[default]
    None,
    /// Hardware multisampling with two samples per pixel.
    Msaa2x,
    /// Hardware multisampling with four samples per pixel.
    Msaa4x,
    /// Hardware multisampling with eight samples per pixel.
    Msaa8x,
    /// Hardware multisampling with sixteen samples per pixel.
    Msaa16x,
    /// Fast approximate anti-aliasing as a screen-space pass.
    Fxaa,
    /// Jittered temporal accumulation with depth-based history reprojection.
    Taa,
}

impl AntiAliasing {
    pub(crate) fn sample_count(self) -> u32 {
        match self {
            Self::Msaa2x => 2,
            Self::Msaa4x => 4,
            Self::Msaa8x => 8,
            Self::Msaa16x => 16,
            Self::None | Self::Fxaa | Self::Taa => 1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_select_the_expected_sample_counts() {
        assert_eq!(AntiAliasing::None.sample_count(), 1);
        assert_eq!(AntiAliasing::Msaa2x.sample_count(), 2);
        assert_eq!(AntiAliasing::Msaa4x.sample_count(), 4);
        assert_eq!(AntiAliasing::Msaa8x.sample_count(), 8);
        assert_eq!(AntiAliasing::Msaa16x.sample_count(), 16);
    }
}
