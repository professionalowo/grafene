use grafene_shared::Color;
use leptos::prelude::window;

pub(super) type Palette = [[f32; 3]; Color::ALL.len()];

/// Parses `rgb(37, 125, 224)`
fn parse_rgb(text: &str) -> [f32; 3] {
    let mut parts = text
        .split(|c: char| !c.is_ascii_digit() && c != '.')
        .filter_map(|p| p.parse::<f32>().ok());
    [(); 3].map(|()| parts.next().unwrap_or(128.0) / 255.0)
}

/// style.css defines the colors, only a real element can resolve them
pub(super) fn resolve(canvas: &web_sys::HtmlCanvasElement, color: Color) -> [f32; 3] {
    let style = web_sys::HtmlElement::style(canvas);
    let _ = style.set_property("color", color.css());
    let computed = window().get_computed_style(canvas).ok().flatten();
    let text = computed.and_then(|c| c.get_property_value("color").ok());
    parse_rgb(&text.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_color() {
        assert_eq!(parse_rgb("rgb(255, 0, 51)"), [1.0, 0.0, 0.2]);
        assert_eq!(parse_rgb("rgba(255, 0, 51, 0.5)"), [1.0, 0.0, 0.2]);
        assert_eq!(parse_rgb(""), [128.0 / 255.0; 3]);
    }
}
