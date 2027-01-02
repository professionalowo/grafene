use crate::{Color, Finite};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reading {
    pub name: Arc<str>,
    pub value: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Data {
    /// Only the layout is known, the values are on their way
    #[default]
    Pending,
    Failed(String),
    Ready {
        now: Box<[Reading]>,
        series: Vec<Series>,
    },
}

impl Data {
    /// Empty unless the data is `Ready`
    pub fn now(&self) -> &[Reading] {
        match self {
            Self::Ready { now, .. } => now,
            Self::Pending | Self::Failed(_) => &[],
        }
    }

    /// Empty unless the data is `Ready`
    pub fn series(&self) -> &[Series] {
        match self {
            Self::Ready { series, .. } => series,
            Self::Pending | Self::Failed(_) => &[],
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Series {
    pub name: Arc<str>,
    pub color: Color,
    /// Index into the queries of the panel
    pub query: usize,
    /// The color is set in dashboards.toml, not assigned
    pub fixed: bool,
    pub points: Box<[Option<Finite>]>,
}

impl Series {
    pub fn value(&self, i: usize) -> Option<f64> {
        self.points.get(i).copied().flatten().map(f64::from)
    }
}
