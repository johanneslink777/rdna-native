//! Samplers as the host describes them, from the console's sampler
//! description (`CreateSamplerX`), which names the hardware's sampler
//! fields. (Immediate samplers in shader code come decoded with the
//! translation.)

use windows::Win32::Graphics::Direct3D12::*;

/// The fields both forms share.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Fields {
    /// Point 0, bilinear 1, anisotropic point 2, anisotropic bilinear 3.
    mag: u32,
    min: u32,
    /// None 0, point 1, linear 2.
    mip: u32,
    /// Plain 0, minimum 1, maximum 2.
    mode: u32,
    /// Host address modes.
    address: [u32; 3],
    anisotropy: u32,
    /// Host comparison function.
    compare: u32,
    min_lod: f32,
    max_lod: f32,
    bias: f32,
    secondary_bias: f32,
    border: [f32; 4],
}

// These options are fixed for the process so identical title sampler
// descriptions always produce identical descriptors throughout the run.
fn texture_detail() -> (u32, f32, bool) {
    static DETAIL: std::sync::OnceLock<(u32, f32, bool)> = std::sync::OnceLock::new();
    *DETAIL.get_or_init(|| {
        let minimum = std::env::var("LARP_TEXTURE_ANISOTROPY")
            .ok()
            .and_then(|v| v.parse::<u32>().ok())
            .filter(|v| matches!(v, 4 | 8 | 16))
            .unwrap_or(1);
        let bias = std::env::var("LARP_TEXTURE_MIP_BIAS")
            .ok()
            .and_then(|v| v.parse::<f32>().ok())
            .filter(|v| v.is_finite())
            .map_or(0.0, |v| v.clamp(-0.5, 0.5));
        let compensate =
            std::env::var("LARP_TEXTURE_MIP_COMPENSATION").is_ok_and(|value| value.trim() == "1");
        if minimum > 1 || bias != 0.0 || compensate {
            tracing::info!(
                minimum,
                bias,
                compensate,
                "texture detail: dynamic anisotropic sampler override"
            );
        }
        (minimum, bias, compensate)
    })
}

fn texture_sampling(
    source_anisotropy: u32,
    source_bias: f32,
    ordinary_mipped_aniso: bool,
    minimum: u32,
    adjustment: f32,
) -> (u32, f32) {
    if !ordinary_mipped_aniso || !source_bias.is_finite() {
        return (source_anisotropy, source_bias);
    }
    let anisotropy = source_anisotropy.max(minimum);
    let bias = if adjustment == 0.0 {
        source_bias
    } else {
        (source_bias + adjustment).clamp(-16.0, 15.99)
    };
    (anisotropy, bias)
}

fn limited_bias(secondary: f32, manual: f32, compensate: bool) -> f32 {
    // Limit the combined adjustment so the opt-in still compares conservatively
    // with the stock sampler. Invalid secondary values retain the manual bias.
    let title = if compensate && secondary.is_finite() {
        secondary.clamp(-0.5, 0.5)
    } else {
        0.0
    };
    (title + manual).clamp(-0.5, 0.5)
}

impl Fields {
    fn host(&self) -> D3D12_SAMPLER_DESC {
        let linear = |f: u32| u32::from(f == 1 || f == 3);
        let aniso = self.mag >= 2 || self.min >= 2;
        // The console compares when the instruction says so, with the
        // sampler's function; the host needs a comparison sampler for that.
        // A sampler given a real test (less ... greater-or-equal) is one;
        // never, always and none are plain samplers.
        const LESS: u32 = 2;
        const GREATER_EQUAL: u32 = 7;
        let compares = (LESS..=GREATER_EQUAL).contains(&self.compare);
        let reduction = match self.mode {
            1 => 2,
            2 => 3,
            _ => u32::from(compares),
        };
        let filter = if aniso {
            0x55
        } else {
            linear(self.min) << 4 | linear(self.mag) << 2 | u32::from(self.mip == 2)
        };
        let (minimum, manual, compensate) = texture_detail();
        let adjustment = limited_bias(self.secondary_bias, manual, compensate);
        let texture = aniso && reduction == 0 && self.mip != 0 && self.min_lod < self.max_lod;
        let (anisotropy, bias) = texture_sampling(
            self.anisotropy.clamp(1, 16),
            self.bias,
            texture,
            minimum,
            adjustment,
        );
        D3D12_SAMPLER_DESC {
            Filter: D3D12_FILTER((reduction << 7 | filter) as i32),
            AddressU: D3D12_TEXTURE_ADDRESS_MODE(self.address[0] as i32),
            AddressV: D3D12_TEXTURE_ADDRESS_MODE(self.address[1] as i32),
            AddressW: D3D12_TEXTURE_ADDRESS_MODE(self.address[2] as i32),
            MipLODBias: bias,
            MaxAnisotropy: if aniso { anisotropy } else { 1 },
            ComparisonFunc: D3D12_COMPARISON_FUNC(self.compare.max(1) as i32),
            BorderColor: self.border,
            MinLOD: self.min_lod,
            // Without a mip filter the console samples mip 0 only.
            MaxLOD: if self.mip == 0 {
                self.min_lod
            } else {
                self.max_lod
            },
        }
    }
}

/// The console's sampler description (27 words): flags, magnification,
/// minification, mip and depth filters, filter mode, three address modes,
/// minimum and maximum LOD, LOD bias, secondary bias, anisotropy, its bias
/// and threshold, comparison, border color, then tuning words.
pub(crate) fn console(words: &[u32; 27]) -> D3D12_SAMPLER_DESC {
    let f = |i: usize| f32::from_bits(words[i]);
    Fields {
        mag: words[1],
        min: words[2],
        mip: words[3],
        mode: words[5],
        address: [words[6], words[7], words[8]],
        min_lod: f(9),
        max_lod: f(10),
        bias: f(11),
        secondary_bias: f(12),
        anisotropy: words[13],
        compare: words[16],
        border: [f(17), f(18), f(19), f(20)],
    }
    .host()
}

#[test]
fn texture_detail_preserves_title_bias_and_non_material_samplers() {
    assert_eq!(texture_sampling(4, -0.67, true, 1, 0.0), (4, -0.67));
    assert_eq!(texture_sampling(4, -0.5, true, 8, -0.25), (8, -0.75));
    assert_eq!(texture_sampling(4, 0.0, false, 16, -0.5), (4, 0.0));
    assert_eq!(texture_sampling(16, 0.0, true, 4, 0.25), (16, 0.25));
    assert_eq!(limited_bias(-1.6, 0.0, false), 0.0);
    assert_eq!(limited_bias(-1.6, -0.25, true), -0.5);
    assert_eq!(limited_bias(-0.25, 0.125, true), -0.125);
    assert_eq!(limited_bias(f32::NAN, 0.25, true), 0.25);
}
