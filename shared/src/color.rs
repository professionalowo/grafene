use serde::{Deserialize, Serialize};

/// The variant order is the slot number in style.css
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Color {
    #[default]
    Gray,
    Blue,
    Orange,
    Teal,
    Yellow,
    Pink,
    Green,
    Violet,
    Red,
}

impl Color {
    /// In the order of automatic assignment
    pub const ALL: [(Self, &str); 9] = [
        (Self::Blue, "Blau"),
        (Self::Orange, "Orange"),
        (Self::Teal, "Türkis"),
        (Self::Yellow, "Gelb"),
        (Self::Pink, "Pink"),
        (Self::Green, "Grün"),
        (Self::Violet, "Violett"),
        (Self::Red, "Rot"),
        (Self::Gray, "Grau"),
    ];

    pub fn auto() -> impl Iterator<Item = Self> {
        let colors = Self::ALL.into_iter().map(|(color, _)| color);
        colors.filter(|color| *color != Self::Gray)
    }

    pub const fn css(self) -> &'static str {
        match self {
            Self::Gray => "var(--c0)",
            Self::Blue => "var(--c1)",
            Self::Orange => "var(--c2)",
            Self::Teal => "var(--c3)",
            Self::Yellow => "var(--c4)",
            Self::Pink => "var(--c5)",
            Self::Green => "var(--c6)",
            Self::Violet => "var(--c7)",
            Self::Red => "var(--c8)",
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Gray => "gray",
            Self::Blue => "blue",
            Self::Orange => "orange",
            Self::Teal => "teal",
            Self::Yellow => "yellow",
            Self::Pink => "pink",
            Self::Green => "green",
            Self::Violet => "violet",
            Self::Red => "red",
        }
    }
}
