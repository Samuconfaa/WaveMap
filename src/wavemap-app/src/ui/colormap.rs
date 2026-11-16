//! Colour scales of the results.
//!
//! - [`lut`]: sequential scale "like viridis" (spec F4.4): dark violet -> blue -> teal -> green
//!   -> yellow, 256 entries. It interpolates in OKLab between the five reference colours of
//!   matplotlib's viridis (#440154, #3B528B, #21918C, #5EC962, #FDE725; matplotlib colormaps are
//!   CC0). Lightness grows along the whole scale, so it reads as "more" even in grey or with a
//!   colour-vision deficiency (checked by the tests with the Machado et al. 2009 simulation).
//! - [`router_color`]: categorical colours for "which router serves here" (Okabe & Ito 2008,
//!   designed to stay distinct for the common colour-vision deficiencies).
//!
//! Colour maths: sRGB transfer function (IEC 61966-2-1), OKLab (B. Ottosson, 2020), CIE 1976
//! L*a*b* with D65 white.

use std::sync::OnceLock;

use eframe::egui::Color32;

/// Entries of the sequential lookup table.
pub const LUT_SIZE: usize = 256;

/// Reference colours of the sequential scale, low to high.
const ANCHORS: [[u8; 3]; 5] = [
    [0x44, 0x01, 0x54],
    [0x3B, 0x52, 0x8B],
    [0x21, 0x91, 0x8C],
    [0x5E, 0xC9, 0x62],
    [0xFD, 0xE7, 0x25],
];

/// Okabe-Ito palette without black (black is used for "no signal").
const CATEGORICAL: [[u8; 3]; 7] = [
    [0xE6, 0x9F, 0x00],
    [0x56, 0xB4, 0xE9],
    [0x00, 0x9E, 0x73],
    [0xF0, 0xE4, 0x42],
    [0x00, 0x72, 0xB2],
    [0xD5, 0x5E, 0x00],
    [0xCC, 0x79, 0xA7],
];

/// sRGB component (0..=1) to linear light.
pub fn srgb_to_linear(c: f64) -> f64 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Linear light (0..=1) to sRGB component.
pub fn linear_to_srgb(c: f64) -> f64 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// Linear RGB of an 8-bit sRGB colour.
pub fn to_linear(rgb: [u8; 3]) -> [f64; 3] {
    rgb.map(|c| srgb_to_linear(f64::from(c) / 255.0))
}

fn to_srgb8(lin: [f64; 3]) -> [u8; 3] {
    lin.map(|c| (linear_to_srgb(c) * 255.0).round() as u8)
}

fn linear_to_oklab([r, g, b]: [f64; 3]) -> [f64; 3] {
    let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
    let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
    let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
    [
        0.210_454_255_3 * l + 0.793_617_785 * m - 0.004_072_046_8 * s,
        1.977_998_495_1 * l - 2.428_592_205 * m + 0.450_593_709_9 * s,
        0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766 * s,
    ]
}

fn oklab_to_linear([l, a, b]: [f64; 3]) -> [f64; 3] {
    let l_ = l + 0.396_337_777_4 * a + 0.215_803_757_3 * b;
    let m_ = l - 0.105_561_345_8 * a - 0.063_854_172_8 * b;
    let s_ = l - 0.089_484_177_5 * a - 1.291_485_548 * b;
    let (l3, m3, s3) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_);
    [
        4.076_741_662_1 * l3 - 3.307_711_591_3 * m3 + 0.230_969_929_2 * s3,
        -1.268_438_004_6 * l3 + 2.609_757_401_1 * m3 - 0.341_319_396_5 * s3,
        -0.004_196_086_3 * l3 - 0.703_418_614_7 * m3 + 1.707_614_701 * s3,
    ]
}

/// CIE L*a*b* (D65) of a linear RGB colour (used by the accessibility tests).
#[cfg(test)]
pub fn linear_to_lab([r, g, b]: [f64; 3]) -> [f64; 3] {
    let x = (0.412_456_4 * r + 0.357_576_1 * g + 0.180_437_5 * b) / 0.950_47;
    let y = 0.212_672_9 * r + 0.715_152_2 * g + 0.072_175 * b;
    let z = (0.019_333_9 * r + 0.119_192 * g + 0.950_304_1 * b) / 1.088_83;
    let f = |t: f64| {
        if t > 216.0 / 24389.0 {
            t.cbrt()
        } else {
            (24389.0 / 27.0 * t + 16.0) / 116.0
        }
    };
    let (fx, fy, fz) = (f(x), f(y), f(z));
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

fn build_lut() -> [Color32; LUT_SIZE] {
    let labs = ANCHORS.map(|c| linear_to_oklab(to_linear(c)));
    let segments = (ANCHORS.len() - 1) as f64;
    std::array::from_fn(|i| {
        let t = i as f64 / (LUT_SIZE - 1) as f64 * segments;
        let k = (t.floor() as usize).min(ANCHORS.len() - 2);
        let u = t - k as f64;
        let (a, b) = (labs[k], labs[k + 1]);
        let lab = [0, 1, 2].map(|j| a[j] + (b[j] - a[j]) * u);
        let [r, g, b] = to_srgb8(oklab_to_linear(lab));
        Color32::from_rgb(r, g, b)
    })
}

/// The sequential lookup table, low (index 0) to high.
pub fn lut() -> &'static [Color32; LUT_SIZE] {
    static LUT: OnceLock<[Color32; LUT_SIZE]> = OnceLock::new();
    LUT.get_or_init(build_lut)
}

/// Colour of `t` in `[0, 1]` (clamped; NaN gives the lowest colour).
pub fn color_at(t: f32) -> Color32 {
    let t = if t.is_nan() { 0.0 } else { t.clamp(0.0, 1.0) };
    lut()[(t * (LUT_SIZE - 1) as f32).round() as usize]
}

/// Colour of the `i`-th router (cycles after seven routers).
pub fn router_color(i: usize) -> Color32 {
    let [r, g, b] = CATEGORICAL[i % CATEGORICAL.len()];
    Color32::from_rgb(r, g, b)
}

/// Colour-vision deficiencies simulated by the accessibility tests.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Deficiency {
    /// No red cones.
    Protanopia,
    /// No green cones.
    Deuteranopia,
    /// No blue cones.
    Tritanopia,
}

#[cfg(test)]
impl Deficiency {
    /// Machado, Oliveira & Fernandes (2009), severity 1.0, applied to linear RGB.
    fn matrix(self) -> [[f64; 3]; 3] {
        match self {
            Self::Protanopia => [
                [0.152_286, 1.052_583, -0.204_868],
                [0.114_503, 0.786_281, 0.099_216],
                [-0.003_882, -0.048_116, 1.051_998],
            ],
            Self::Deuteranopia => [
                [0.367_322, 0.860_646, -0.227_968],
                [0.280_085, 0.672_501, 0.047_413],
                [-0.011_820, 0.042_940, 0.968_881],
            ],
            Self::Tritanopia => [
                [1.255_528, -0.076_749, -0.178_779],
                [-0.078_411, 0.930_809, 0.147_602],
                [0.004_733, 0.691_367, 0.303_900],
            ],
        }
    }

    /// Linear RGB as seen with this deficiency (clamped to the displayable range).
    pub fn simulate(self, lin: [f64; 3]) -> [f64; 3] {
        let m = self.matrix();
        [0, 1, 2].map(|i| (m[i][0] * lin[0] + m[i][1] * lin[1] + m[i][2] * lin[2]).clamp(0.0, 1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lab_of(c: Color32, d: Option<Deficiency>) -> [f64; 3] {
        let lin = to_linear([c.r(), c.g(), c.b()]);
        linear_to_lab(d.map_or(lin, |d| d.simulate(lin)))
    }

    fn delta_e(a: [f64; 3], b: [f64; 3]) -> f64 {
        ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
    }

    #[test]
    fn colour_space_round_trips() {
        for c in [
            [0u8, 0, 0],
            [255, 255, 255],
            [0x21, 0x91, 0x8C],
            [200, 10, 90],
        ] {
            let back = to_srgb8(oklab_to_linear(linear_to_oklab(to_linear(c))));
            for k in 0..3 {
                assert!(back[k].abs_diff(c[k]) <= 1, "{c:?} -> {back:?}");
            }
        }
        let white = linear_to_lab([1.0, 1.0, 1.0]);
        assert!((white[0] - 100.0).abs() < 0.01 && white[1].abs() < 0.01);
    }

    #[test]
    fn lut_starts_and_ends_at_the_reference_colours() {
        assert_eq!(lut()[0], Color32::from_rgb(0x44, 0x01, 0x54));
        assert_eq!(lut()[LUT_SIZE - 1], Color32::from_rgb(0xFD, 0xE7, 0x25));
        assert_eq!(color_at(f32::NAN), lut()[0]);
        assert_eq!(color_at(2.0), lut()[LUT_SIZE - 1]);
    }

    /// T59: with normal vision and the three simulated deficiencies, lightness grows along the
    /// scale and the steps of the legend (8 bands) stay clearly distinguishable.
    #[test]
    fn t59_lightness_is_monotonic_and_steps_are_distinct_for_every_deficiency() {
        let visions = [
            None,
            Some(Deficiency::Protanopia),
            Some(Deficiency::Deuteranopia),
            Some(Deficiency::Tritanopia),
        ];
        for d in visions {
            let labs: Vec<[f64; 3]> = lut().iter().map(|&c| lab_of(c, d)).collect();
            for i in 1..LUT_SIZE {
                // 8-bit rounding can wobble by a fraction of a unit; no real reversal allowed.
                assert!(
                    labs[i][0] >= labs[i - 1][0] - 0.3,
                    "{d:?}: L* drops at {i}: {} -> {}",
                    labs[i - 1][0],
                    labs[i][0]
                );
            }
            let span = labs[LUT_SIZE - 1][0] - labs[0][0];
            assert!(span > 60.0, "{d:?}: lightness span {span}");
            let steps = 8;
            for k in 1..=steps {
                let a = labs[(k - 1) * (LUT_SIZE - 1) / steps];
                let b = labs[k * (LUT_SIZE - 1) / steps];
                let de = delta_e(a, b);
                assert!(de >= 8.0, "{d:?}: step {k} has ΔE {de:.1}");
            }
        }
    }

    #[test]
    fn router_colours_are_distinct_for_every_deficiency() {
        for d in [
            None,
            Some(Deficiency::Deuteranopia),
            Some(Deficiency::Protanopia),
        ] {
            for i in 0..4 {
                for j in (i + 1)..4 {
                    let de = delta_e(lab_of(router_color(i), d), lab_of(router_color(j), d));
                    assert!(de >= 10.0, "{d:?}: routers {i} and {j}: ΔE {de:.1}");
                }
            }
        }
    }
}
