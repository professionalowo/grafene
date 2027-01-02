use super::{
    error::PrometheusError,
    points::Points,
    response::{Labels, Measurement, Text},
};
use grafene_shared::{Grid, Reading, Series};
use serde::{
    Deserialize, Deserializer,
    de::{DeserializeSeed, Error, IgnoredAny, MapAccess, SeqAccess, Visitor},
};
use std::fmt;

/// Reads an answer of Prometheus in one pass, `S` turns each entry of `data.result` into a `T`
pub(super) struct ReadAnswer<S>(pub(super) S);
struct ReadData<S>(S);
struct ReadResult<S>(S);

/// For `/query`, skips entries without a value
#[derive(Clone, Copy)]
pub(super) struct ReadReading<'a> {
    pub(super) legend: &'a str,
}

/// For `/query_range`
#[derive(Clone, Copy)]
pub(super) struct ReadSeries<'a> {
    pub(super) legend: &'a str,
    pub(super) grid: Grid,
}

impl<'de, T, S: DeserializeSeed<'de, Value = Option<T>> + Copy> DeserializeSeed<'de>
    for ReadAnswer<S>
{
    type Value = Result<Vec<T>, PrometheusError>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_map(self)
    }
}

impl<'de, T, S: DeserializeSeed<'de, Value = Option<T>> + Copy> Visitor<'de> for ReadAnswer<S> {
    type Value = Result<Vec<T>, PrometheusError>;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("an answer of Prometheus")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let (mut result, mut error) = (None, None);
        while let Some(Text(key)) = map.next_key()? {
            match &*key {
                "data" => result = Some(map.next_value_seed(ReadData(self.0))?),
                "error" => error = map.next_value()?,
                _ => _ = map.next_value::<IgnoredAny>()?,
            }
        }
        Ok(match (result, error) {
            (Some(result), None) => Ok(result),
            (_, Some(error)) => Err(PrometheusError::Query(error)),
            (None, None) => Err(PrometheusError::Empty),
        })
    }
}

impl<'de, T, S: DeserializeSeed<'de, Value = Option<T>> + Copy> DeserializeSeed<'de>
    for ReadData<S>
{
    type Value = Vec<T>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Vec<T>, D::Error> {
        deserializer.deserialize_map(self)
    }
}

impl<'de, T, S: DeserializeSeed<'de, Value = Option<T>> + Copy> Visitor<'de> for ReadData<S> {
    type Value = Vec<T>;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("an object with a result")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Vec<T>, A::Error> {
        let mut result = None;
        while let Some(Text(key)) = map.next_key()? {
            match &*key {
                "result" => result = Some(map.next_value_seed(ReadResult(self.0))?),
                _ => _ = map.next_value::<IgnoredAny>()?,
            }
        }
        result.ok_or_else(|| A::Error::missing_field("result"))
    }
}

impl<'de, T, S: DeserializeSeed<'de, Value = Option<T>> + Copy> DeserializeSeed<'de>
    for ReadResult<S>
{
    type Value = Vec<T>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Vec<T>, D::Error> {
        deserializer.deserialize_seq(self)
    }
}

impl<'de, T, S: DeserializeSeed<'de, Value = Option<T>> + Copy> Visitor<'de> for ReadResult<S> {
    type Value = Vec<T>;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a list of samples")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Vec<T>, A::Error> {
        let mut out = vec![];
        while let Some(item) = seq.next_element_seed(self.0)? {
            out.extend(item);
        }
        Ok(out)
    }
}

impl<'de> DeserializeSeed<'de> for ReadReading<'_> {
    type Value = Option<Reading>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        #[derive(Deserialize)]
        struct Sample<'a> {
            #[serde(borrow)]
            metric: Labels<'a>,
            value: Option<Measurement>,
        }
        let sample = Sample::deserialize(deserializer)?;
        let value = sample.value.and_then(|measurement| measurement.value.0);
        Ok(value.map(|value| Reading {
            value,
            name: sample.metric.fill(self.legend),
        }))
    }
}

impl<'de> DeserializeSeed<'de> for ReadSeries<'_> {
    type Value = Option<Series>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for ReadSeries<'_> {
    type Value = Option<Series>;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a series")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let (mut name, mut points) = (None, None);
        while let Some(Text(key)) = map.next_key()? {
            match &*key {
                "metric" => name = Some(map.next_value::<Labels>()?.fill(self.legend)),
                "values" => points = Some(map.next_value_seed(Points(self.grid))?),
                _ => _ = map.next_value::<IgnoredAny>()?,
            }
        }
        Ok(Some(Series {
            name: name.ok_or_else(|| A::Error::missing_field("metric"))?,
            points: points.unwrap_or_else(|| vec![None; self.grid.len].into()),
            ..Series::default()
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use grafene_shared::Finite;

    const GRID: Grid = Grid {
        start: 60,
        step: 60,
        len: 2,
    };

    fn read<'de, S, T>(
        seed: S,
        json: &'de str,
    ) -> serde_json::Result<Result<Vec<T>, PrometheusError>>
    where
        S: DeserializeSeed<'de, Value = Option<T>> + Copy,
    {
        ReadAnswer(seed).deserialize(&mut serde_json::Deserializer::from_str(json))
    }

    #[test]
    fn reads_series() {
        let seed = ReadSeries {
            legend: "{{name}}",
            grid: GRID,
        };
        let json = r#"{"status": "success", "data": {"resultType": "matrix", "result": [
            {"metric": {"job": "x", "name": "a"}, "values": [[60, "1"], [120, "NaN"]]},
            {"values": [[120, "2"]], "histograms": [[60, {}]], "metric": {"name": "b"}},
            {"metric": {"name": "c"}}
        ]}, "warnings": ["w"]}"#;
        let result = read(seed, json).unwrap().unwrap();
        let series: Vec<_> = result.iter().map(|s| (&*s.name, &*s.points)).collect();
        assert_eq!(
            series,
            [
                ("a", &[Finite::new(1.0), None][..]),
                ("b", &[None, Finite::new(2.0)]),
                ("c", &[None, None])
            ]
        );
        assert!(read(seed, r#"{"data": {"result": [{"values": []}]}}"#).is_err());
        assert!(read(seed, r#"{"data": {}}"#).is_err());
    }

    #[test]
    fn reads_readings() {
        let seed = ReadReading { legend: "{{name}}" };
        let json = r#"{"data": {"result": [
            {"metric": {"name": "a"}, "value": [60, "1.5"]},
            {"metric": {"name": "b"}, "value": [60, "NaN"]},
            {"metric": {"name": "c"}}
        ]}}"#;
        let result = read(seed, json).unwrap().unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!((&*result[0].name, result[0].value), ("a", 1.5));
        for json in [
            r#"{"status": "error", "error": "bad"}"#,
            r#"{"data": {"result": []}, "error": "bad"}"#,
        ] {
            let failed = read(seed, json).unwrap();
            assert!(matches!(failed, Err(PrometheusError::Query(e)) if e == "bad"));
        }
        let empty = read(seed, r#"{"status": "success"}"#).unwrap();
        assert!(matches!(empty, Err(PrometheusError::Empty)));
    }
}
