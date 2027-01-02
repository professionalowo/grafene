use crate::Color;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Dashboard,
    Row(usize),
    Panel { row: usize, index: usize },
}

/// `old` must match the current title, so a stale page cannot rename the wrong entry
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rename {
    pub target: Target,
    pub old: String,
    pub new: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorChoice {
    Auto,
    Fixed(Color),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Recolor {
    pub row: usize,
    pub index: usize,
    /// Must match the current title, like `Rename::old`
    pub title: Arc<str>,
    pub query: usize,
    pub series: Arc<str>,
    pub color: ColorChoice,
}
