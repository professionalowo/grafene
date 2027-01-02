use serde::{Deserialize, Serialize, Serializer};
use std::num::NonZeroU32;
use thiserror::Error;

/// Neither NaN nor infinite. `Option<Finite>` is as small as an `f32`
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(try_from = "f32")]
pub struct Finite(
    /// The bits of the number, combined with those of NaN. Only NaN itself would result in 0
    NonZeroU32,
);

#[derive(Clone, Copy, Debug, PartialEq, Error)]
#[error("die Zahl ist nicht endlich")]
pub struct NotFinite;

const NAN: u32 = f32::NAN.to_bits();

impl Finite {
    pub fn new(value: f32) -> Option<Self> {
        let bits = value.is_finite().then(|| value.to_bits() ^ NAN)?;
        NonZeroU32::new(bits).map(Self)
    }

    pub const fn get(self) -> f32 {
        f32::from_bits(self.0.get() ^ NAN)
    }
}

impl TryFrom<f32> for Finite {
    type Error = NotFinite;

    fn try_from(value: f32) -> Result<Self, Self::Error> {
        Self::new(value).ok_or(NotFinite)
    }
}

impl From<Finite> for f64 {
    fn from(value: Finite) -> Self {
        value.get().into()
    }
}

/// Keeps 5 significant digits
impl Serialize for Finite {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_f32(round(self.get()))
    }
}

/// Covers every exponent that `round` needs for an `f32`
static POWERS_OF_TEN: [f64; 96] = {
    let mut powers = [1.0; 96];
    let mut i = 0;
    while i < powers.len() {
        let mut power = 1.0;
        let mut step = 0;
        while step < i.abs_diff(ONE) {
            power *= 10.0;
            step += 1;
        }
        powers[i] = if i < ONE { 1.0 / power } else { power };
        i += 1;
    }
    powers
};
/// The place of 10^0 in `POWERS_OF_TEN`
const ONE: usize = 46;

fn power_of_ten(exponent: i32) -> f64 {
    POWERS_OF_TEN[(ONE as i32 + exponent) as usize]
}

/// `value` must not be 0
fn decimal_exponent(value: f64) -> i32 {
    let binary = (value.to_bits() >> 52 & 0x7ff) as i32 - 1023;
    // 1233 / 4096 is log10(2). The result can be one too low
    let estimate = (binary * 1233) >> 12;
    estimate + i32::from(value.abs() >= power_of_ten(estimate + 1))
}

fn round(value: f32) -> f32 {
    if value == 0.0 {
        return value;
    }
    let value = f64::from(value);
    let scale = power_of_ten(4 - decimal_exponent(value));
    ((value * scale).round() / scale) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_finite_numbers() {
        assert_eq!(size_of::<Option<Finite>>(), 4);
        for value in [0.0, -0.0, 1.5, -1.5, f32::MAX, f32::MIN, f32::from_bits(1)] {
            let kept = Finite::new(value).unwrap().get();
            assert_eq!(kept.to_bits(), value.to_bits());
        }
        for value in [f32::NAN, -f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(Finite::new(value), None);
        }
    }

    #[test]
    fn json() {
        let points = [Finite::new(12.345678), None];
        let json = serde_json::to_string(&points).unwrap();
        assert_eq!(json, "[12.346,null]");
        let read: [Option<Finite>; 2] = serde_json::from_str(&json).unwrap();
        assert_eq!(read, [Finite::new(12.346), None]);
        let error = serde_json::from_str::<Finite>("1e39").unwrap_err();
        assert!(error.to_string().starts_with(&NotFinite.to_string()));
    }

    #[test]
    fn rounds() {
        for (value, short) in [
            (0.0, 0.0),
            (12.345678, 12.346),
            (-0.001234567, -0.0012346),
            (999_999.0, 1_000_000.0),
            (1_234_567_890.0, 1_234_600_000.0),
            (42.0, 42.0),
        ] {
            assert_eq!(round(value), short);
        }
        assert!(round(f32::MAX).is_finite() && round(f32::from_bits(1)) > 0.0);
    }

    #[test]
    fn rounds_like_logarithms() {
        let positive = (1..f32::INFINITY.to_bits()).step_by(9973);
        for value in positive.map(f32::from_bits) {
            let exact = f64::from(value);
            let scale = 10f64.powi(4 - exact.log10().floor() as i32);
            let expected = ((exact * scale).round() / scale) as f32;
            assert_eq!(round(value), expected, "{value:e}");
            assert_eq!(round(-value), -expected, "{value:e}");
        }
    }
}
