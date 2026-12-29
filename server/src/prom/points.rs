use super::response::Measurement;
use grafene_shared::Grid;
use serde::{
    Deserializer,
    de::{DeserializeSeed, SeqAccess, Visitor},
};
use serde_json::value::RawValue;
use std::fmt;

pub(super) fn points(
    values: Option<&RawValue>,
    grid: Grid,
) -> serde_json::Result<Box<[Option<f32>]>> {
    let mut points = vec![None; grid.len].into_boxed_slice();
    if let Some(json) = values {
        let fill = Fill {
            grid,
            points: &mut points,
        };
        fill.deserialize(&mut serde_json::Deserializer::from_str(json.get()))?;
    }
    Ok(points)
}

/// A plain `Deserialize` cannot receive the grid, a `DeserializeSeed` can
struct Fill<'a> {
    grid: Grid,
    points: &'a mut [Option<f32>],
}

impl<'de> DeserializeSeed<'de> for Fill<'_> {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_seq(self)
    }
}

impl<'de> Visitor<'de> for Fill<'_> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a list of measurements")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        while let Some(Measurement { time, value }) = seq.next_element()? {
            let index = (time as i64 - self.grid.start) / self.grid.step;
            let index = usize::try_from(index).ok();
            if let Some(point) = index.and_then(|i| self.points.get_mut(i)) {
                *point = value.0.map(|v| v as f32);
            }
        }
        Ok(())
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
        let read = |json: &str| points(Some(serde_json::from_str(json).unwrap()), grid);
        let out = read(r#"[[60, "1"], [180, "3"], [240, "4"]]"#).unwrap();
        assert_eq!(*out, [Some(1.0), None, Some(3.0)]);
        assert!(read(r#"{"a": 1}"#).is_err());
        assert!(read(r#"[[60, "1"], [120]]"#).is_err());
        assert_eq!(*points(None, grid).unwrap(), [None; 3]);
    }
}
