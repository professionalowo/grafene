use compact_str::CompactString;
use serde::{Deserialize, Deserializer, de::Visitor};
use serde_json::value::RawValue;
use std::{
    borrow::{Borrow, Cow},
    collections::BTreeMap,
    fmt,
    sync::Arc,
};

#[derive(Deserialize)]
pub(super) struct Response<'a> {
    #[serde(borrow)]
    pub(super) data: Option<ResultData<'a>>,
    pub(super) error: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct ResultData<'a> {
    #[serde(borrow)]
    pub(super) result: Box<[Sample<'a>]>,
}

#[derive(Deserialize)]
pub(super) struct Sample<'a> {
    #[serde(borrow)]
    pub(super) metric: Labels<'a>,
    /// From `/query`
    pub(super) value: Option<Measurement>,
    /// From `/query_range`, a list of `Measurement` that `points` reads
    #[serde(borrow)]
    pub(super) values: Option<&'a RawValue>,
}

/// Arrives as an array with two entries, serde fills the fields in order
#[derive(Deserialize)]
pub(super) struct Measurement {
    pub(super) time: f64,
    pub(super) value: Value,
}

/// Arrives as text. NaN and Inf count as no value
#[derive(Debug, PartialEq)]
pub(super) struct Value(pub(super) Option<f64>);

impl<'de> Deserialize<'de> for Value {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Text;
        impl Visitor<'_> for Text {
            type Value = Value;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a number as text")
            }
            fn visit_str<E>(self, text: &str) -> Result<Value, E> {
                Ok(Value(text.parse().ok().filter(|v: &f64| v.is_finite())))
            }
        }
        deserializer.deserialize_str(Text)
    }
}

#[derive(Deserialize, PartialEq, Eq, PartialOrd, Ord)]
struct Text<'a>(#[serde(borrow)] Cow<'a, str>);

impl Borrow<str> for Text<'_> {
    fn borrow(&self) -> &str {
        &self.0
    }
}

#[derive(Deserialize)]
pub(super) struct Labels<'a>(#[serde(borrow)] BTreeMap<Text<'a>, Text<'a>>);

impl Labels<'_> {
    pub(super) fn fill(&self, template: &str) -> Arc<str> {
        let mut out = CompactString::default();
        let mut rest = template;
        while let Some((text, tail)) = rest.split_once("{{")
            && let Some((key, tail)) = tail.split_once("}}")
        {
            out.push_str(text);
            match self.0.get(key) {
                Some(value) => out.push_str(&value.0),
                None => out.extend(["{{", key, "}}"]),
            }
            rest = tail;
        }
        out.push_str(rest);
        out.as_str().into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_measurements() {
        let json =
            r#"[[1, "1.5"], [2.5, "NaN"], [3, "+Inf"], [4, "-2e-3"], [5, "\u0031"], [6, ""]]"#;
        let values: Vec<Measurement> = serde_json::from_str(json).unwrap();
        assert_eq!(values[1].time, 2.5);
        let values: Vec<_> = values.into_iter().map(|m| m.value.0).collect();
        assert_eq!(
            values,
            [Some(1.5), None, None, Some(-0.002), Some(1.0), None]
        );
        assert!(serde_json::from_str::<Value>("1.5").is_err());
    }

    #[test]
    fn fills_legend() {
        let labels: Labels = serde_json::from_str(r#"{"port": "22", "protokoll": "TCP"}"#).unwrap();
        assert_eq!(&*labels.fill("Port {{port}} {{protokoll}}"), "Port 22 TCP");
        for (template, text) in [
            ("", ""),
            ("CPU", "CPU"),
            ("{{port}}", "22"),
            ("{{fehlt}}/{{port}}", "{{fehlt}}/22"),
            ("{{port}} {{offen", "22 {{offen"),
        ] {
            assert_eq!(&*labels.fill(template), text);
        }
        let labels: Labels =
            serde_json::from_str(r#"{"a": "{{b}}", "b": "x", "c": "\"\u00e4\""}"#).unwrap();
        assert_eq!(&*labels.fill("{{a}}"), "{{b}}");
        assert_eq!(&*labels.fill("{{c}}"), "\"ä\"");
        let borrowed = |key: &str| matches!(labels.0[key].0, Cow::Borrowed(_));
        assert!(borrowed("a") && !borrowed("c"));
    }
}
