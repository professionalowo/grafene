mod color;
mod data;
mod edit;
mod finite;
pub mod format;
mod panel;

pub use color::Color;
pub use data::{Data, Reading, Series};
pub use edit::{ColorChoice, Recolor, Rename, Target};
pub use finite::{Finite, NotFinite};
pub use panel::{Kind, Level, Panel, Step, Unit};

use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub const RANGES: [(u32, &str); 5] = [
    (3_600, "1h"),
    (21_600, "6h"),
    (86_400, "1d"),
    (604_800, "7d"),
    (2_592_000, "30d"),
];
pub const DEFAULT_RANGE: u32 = 21_600;

/// Pixels for charts, grid cells for panels
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Size<T = f32> {
    pub width: T,
    pub height: T,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Login {
    pub password: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BoardInfo {
    pub uid: Arc<str>,
    pub title: Arc<str>,
    /// The layout, the data of all panels is `Pending`
    pub rows: Box<[Row]>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Board {
    pub uid: Arc<str>,
    pub grid: Grid,
    pub rows: Box<[Row]>,
    /// While this is set, the board shows the last valid state
    pub config_error: Option<String>,
    pub editable: bool,
}

/// Point `i` is at `start + i * step` in Unix seconds
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Grid {
    pub start: i64,
    pub step: i64,
    pub len: usize,
}

impl Grid {
    pub const fn end(self) -> i64 {
        self.start + (self.len as i64 - 1) * self.step
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub title: Arc<str>,
    pub panels: Box<[Arc<Panel>]>,
}
