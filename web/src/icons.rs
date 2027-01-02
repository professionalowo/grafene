use leptos::prelude::*;

/// The outline on a 24 by 24 grid
#[derive(Clone, Copy)]
pub struct Icon(&'static str);

pub const CLOCK: Icon = Icon("M12 3a9 9 0 1 1 0 18 9 9 0 0 1 0-18zM12 7v5l3.5 2");
pub const REFRESH: Icon =
    Icon("M20 11a8 8 0 0 0-14.3-4L3 9.5M3 4v5.5h5.5M4 13a8 8 0 0 0 14.3 4l2.7-2.5M21 20v-5.5h-5.5");
pub const INFO: Icon = Icon("M12 3a9 9 0 1 1 0 18 9 9 0 0 1 0-18zM12 11v5M12 8v.01");
pub const DROP: Icon = Icon("M12 3.5s6 6 6 10.5a6 6 0 0 1-12 0c0-4.5 6-10.5 6-10.5z");
pub const LOCK: Icon = Icon(
    "M7.5 11V8a4.5 4.5 0 0 1 9 0v3M6 11h12a1.5 1.5 0 0 1 1.5 1.5v6A1.5 1.5 0 0 1 18 20H6a1.5 1.5 0 0 1-1.5-1.5v-6A1.5 1.5 0 0 1 6 11z",
);
pub const LOGOUT: Icon =
    Icon("M14 4H6a1.5 1.5 0 0 0-1.5 1.5v13A1.5 1.5 0 0 0 6 20h8M10 12h10M16.5 8.5 20 12l-3.5 3.5");
pub const CHECK: Icon = Icon("M5 12.5l4.5 4.5L19 7.5");
pub const CROSS: Icon = Icon("M6.5 6.5l11 11M17.5 6.5l-11 11");
pub const EXCLAMATION: Icon = Icon("M12 4.5v9M12 19v.01");
/// The same hexagon as in icon.svg
pub const LOGO: Icon = Icon("M12 2.6l8.1 4.7v9.4L12 21.4l-8.1-4.7V7.3z");

pub fn icon(Icon(outline): Icon) -> impl IntoView {
    view! { <svg class="icon" viewBox="0 0 24 24" aria-hidden="true"><path d=outline /></svg> }
}
