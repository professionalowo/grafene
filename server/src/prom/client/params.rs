use serde::Serialize;

pub(super) trait Params: Serialize {
    const PATH: &'static str;
}

#[derive(Serialize)]
pub(super) struct InstantParams<'a> {
    pub(super) query: &'a str,
    pub(super) time: i64,
}

impl Params for InstantParams<'_> {
    const PATH: &'static str = "query";
}

#[derive(Serialize)]
pub(super) struct RangeParams<'a> {
    pub(super) query: &'a str,
    pub(super) start: i64,
    pub(super) end: i64,
    pub(super) step: i64,
}

impl Params for RangeParams<'_> {
    const PATH: &'static str = "query_range";
}
