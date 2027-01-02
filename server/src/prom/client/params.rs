use reqwest::{Client, Url};
use serde::Serialize;

pub(super) struct Endpoints {
    query: Url,
    query_range: Url,
}

impl Endpoints {
    pub(super) fn new(http: &Client, prometheus: &str) -> reqwest::Result<Self> {
        let prometheus = prometheus.trim_end_matches('/');
        // Building a request also checks the scheme and the host, `Url::parse` does not
        let endpoint = |path| {
            let request = http.get(format!("{prometheus}/api/v1/{path}")).build()?;
            Ok(request.url().clone())
        };
        Ok(Self {
            query: endpoint("query")?,
            query_range: endpoint("query_range")?,
        })
    }
}

pub(super) trait Params: Serialize {
    fn endpoint(endpoints: &Endpoints) -> &Url;
}

#[derive(Serialize)]
pub(super) struct InstantParams<'a> {
    pub(super) query: &'a str,
    pub(super) time: i64,
}

impl Params for InstantParams<'_> {
    fn endpoint(endpoints: &Endpoints) -> &Url {
        &endpoints.query
    }
}

#[derive(Serialize)]
pub(super) struct RangeParams<'a> {
    pub(super) query: &'a str,
    pub(super) start: i64,
    pub(super) end: i64,
    pub(super) step: i64,
}

impl Params for RangeParams<'_> {
    fn endpoint(endpoints: &Endpoints) -> &Url {
        &endpoints.query_range
    }
}
