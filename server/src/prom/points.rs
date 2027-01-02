use super::response::Measurement;
use grafene_shared::{Finite, Grid};
use serde::{
    Deserializer,
    de::{DeserializeSeed, SeqAccess, Visitor},
};
use std::fmt;

/// Reads a list of measurements and places them on the grid
pub(super) struct Points(pub(super) Grid);

impl<'de> DeserializeSeed<'de> for Points {
    type Value = Box<[Option<Finite>]>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_seq(self)
    }
}

impl<'de> Visitor<'de> for Points {
    type Value = Box<[Option<Finite>]>;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a list of measurements")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let Self(grid) = self;
        let mut points = vec![None; grid.len].into_boxed_slice();
        while let Some(Measurement { time, value }) = seq.next_element()? {
            let index = (time as i64 - grid.start) / grid.step;
            let index = usize::try_from(index).ok();
            if let Some(point) = index.and_then(|i| points.get_mut(i)) {
                *point = value.0.and_then(|v| Finite::new(v as f32));
            }
        }
        Ok(points)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_points() {
        let grid = Grid {
            start: 60,
            step: 60,
            len: 3,
        };
        let read =
            |json: &str| Points(grid).deserialize(&mut serde_json::Deserializer::from_str(json));
        let out = read(r#"[[60, "1"], [180, "3"], [240, "4"]]"#).unwrap();
        assert_eq!(*out, [Finite::new(1.0), None, Finite::new(3.0)]);
        assert!(read(r#"{"a": 1}"#).is_err());
        assert!(read(r#"[[60, "1"], [120]]"#).is_err());
    }
}
