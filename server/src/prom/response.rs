//! Die Antworten von Prometheus als Rust-Typen.
use grafene_shared::Grid;
use serde::{Deserialize, Deserializer, de::Visitor};
use serde_json::value::RawValue;
use std::{
    borrow::{Borrow, Cow},
    collections::BTreeMap,
    fmt,
};

/// Alles mit 'a zeigt in den Text der Antwort, statt ihn zu kopieren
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
    /// Bei /query
    pub(super) value: Option<Measurement>,
    /// Bei /query_range eine Liste von `Measurement`, wird erst in `points` gelesen
    #[serde(borrow)]
    pub(super) values: Option<&'a RawValue>,
}

/// Kommt als Liste mit zwei Eintraegen, serde fuellt die Felder der Reihe nach
#[derive(Deserialize)]
pub(super) struct Measurement {
    time: f64,
    pub(super) value: Value,
}

/// Prometheus schickt Zahlen als Text. Direkt gelesen braucht nicht jeder Messpunkt einen
/// eigenen String. NaN und Inf zaehlen als "kein Wert"
#[derive(Debug, PartialEq)]
pub(super) struct Value(pub(super) Option<f64>);

impl<'de> Deserialize<'de> for Value {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Text;
        impl Visitor<'_> for Text {
            type Value = Value;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("eine Zahl als Text")
            }
            fn visit_str<E>(self, text: &str) -> Result<Value, E> {
                Ok(Value(text.parse().ok().filter(|v: &f64| v.is_finite())))
            }
        }
        deserializer.deserialize_str(Text)
    }
}

/// Kopiert nur, wenn im JSON etwas maskiert ist, etwa ein Anfuehrungszeichen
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
    /// Setzt Labels fuer {{name}} ein. Unbekannte Platzhalter bleiben stehen
    pub(super) fn fill(&self, template: &str) -> String {
        let mut out = String::new();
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
        out + rest
    }
}

/// Legt die Messwerte auf die gemeinsame Zeitachse, Luecken bleiben None
pub(super) fn points(
    values: Option<&RawValue>,
    grid: Grid,
) -> serde_json::Result<Box<[Option<f64>]>> {
    let mut points = vec![None; grid.len].into_boxed_slice();
    let values: Box<[Measurement]> = match values {
        Some(json) => serde_json::from_str(json.get())?,
        None => Box::default(),
    };
    for Measurement { time, value } in values {
        let index = (time as i64 - grid.start) / grid.step;
        if let Some(point) = usize::try_from(index).ok().and_then(|i| points.get_mut(i)) {
            *point = value.0;
        }
    }
    Ok(points)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messwerte_lesen() {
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
    fn punkte_einordnen() {
        let grid = Grid {
            start: 60,
            step: 60,
            len: 3,
        };
        let read = |json: &str| points(Some(serde_json::from_str(json).unwrap()), grid);
        let out = read(r#"[[60, "1"], [180, "3"], [240, "4"]]"#).unwrap();
        assert_eq!(*out, [Some(1.0), None, Some(3.0)]);
        assert!(read(r#"{"a": 1}"#).is_err());
        assert_eq!(*points(None, grid).unwrap(), [None; 3]);
    }

    #[test]
    fn beschriftung() {
        let labels: Labels = serde_json::from_str(r#"{"port": "22", "protokoll": "TCP"}"#).unwrap();
        assert_eq!(labels.fill("Port {{port}} {{protokoll}}"), "Port 22 TCP");
        for (template, text) in [
            ("", ""),
            ("CPU", "CPU"),
            ("{{port}}", "22"),
            ("{{fehlt}}/{{port}}", "{{fehlt}}/22"),
            ("{{port}} {{offen", "22 {{offen"),
        ] {
            assert_eq!(labels.fill(template), text);
        }
        // Eingesetzte Werte sind selbst keine Vorlage
        let labels: Labels =
            serde_json::from_str(r#"{"a": "{{b}}", "b": "x", "c": "\"\u00e4\""}"#).unwrap();
        assert_eq!(labels.fill("{{a}}"), "{{b}}");
        // Nur maskierter Text wird kopiert
        assert_eq!(labels.fill("{{c}}"), "\"ä\"");
        let borrowed = |key: &str| matches!(labels.0[key].0, Cow::Borrowed(_));
        assert!(borrowed("a") && !borrowed("c"));
    }
}
