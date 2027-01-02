use crate::axis::{clock, date, day};
use grafene_shared::{Grid, Panel, format::format};
use leptos::prelude::*;
use std::{borrow::Cow, sync::Arc};

#[component]
pub fn Table(panel: Arc<Panel>, grid: Grid) -> impl IntoView {
    let series = panel.data.series();
    let head = series
        .iter()
        .map(|s| view! { <th scope="col">{s.name.clone()}</th> })
        .collect_view();
    let rows = (0..grid.len).rev().map(|i| {
        let d = date(grid.start + i as i64 * grid.step);
        let cells = series.iter().map(|s| {
            let value = s.value(i);
            view! { <td>{value.map_or(Cow::Borrowed("–"), |v| format(v, panel.unit, None).into())}</td> }
        });
        view! { <tr><td>{day(&d)} " " {clock(&d)}</td>{cells.collect_view()}</tr> }
    });
    view! {
        <div class="table" tabindex="0">
            <table><thead><tr><th scope="col">"Zeit"</th>{head}</tr></thead><tbody>{rows.collect_view()}</tbody></table>
        </div>
    }
}
