mod answer;
mod client;
mod error;
mod grid;
mod points;
mod response;
mod series;

pub use client::Prometheus;

use crate::boards::{self, Container};
use error::PrometheusError;
use futures_util::future::{join_all, try_join, try_join_all};
use grafene_shared::{Board, Data, Grid, Kind, Panel, Reading, Row, Series};
use grid::{grid, rate_window};
use series::{assign_colors, fix_colors, fold_containers};
use std::{
    borrow::Cow,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::time::{Instant, timeout_at};

/// For a whole board, because its queries wait for each other when Prometheus hangs
const BOARD_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Clone, Copy)]
struct Scope<'a> {
    containers: &'a [Container],
    now: i64,
    deadline: Instant,
    grid: Grid,
    /// Replaces `$rate` in queries
    rate: &'a str,
}

impl Prometheus {
    pub async fn board(&self, def: &boards::Board, containers: &[Container], range: u32) -> Board {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        let grid = grid(now, range);
        let scope = Scope {
            containers,
            now,
            deadline: Instant::now() + BOARD_TIMEOUT,
            grid,
            rate: &rate_window(grid),
        };
        let rows = join_all(def.rows.iter().map(|row| self.row(row, scope))).await;
        Board {
            uid: def.uid.clone(),
            grid: scope.grid,
            rows: rows.into(),
            config_error: None,
            editable: false,
        }
    }

    async fn row(&self, def: &boards::Row, scope: Scope<'_>) -> Row {
        let panels = join_all(def.panels.iter().map(|panel| self.panel(panel, scope))).await;
        Row {
            title: def.title.clone(),
            panels: panels.into_iter().map(Arc::new).collect(),
        }
    }

    async fn panel(&self, def: &boards::Panel, scope: Scope<'_>) -> Panel {
        let data = timeout_at(scope.deadline, self.data(def, scope)).await;
        let data = data.unwrap_or(Err(PrometheusError::Timeout));
        let data = data.unwrap_or_else(|error| {
            eprintln!("Panel \"{}\": {error}", def.title);
            Data {
                error: Some(error.to_string()),
                ..Data::default()
            }
        });
        def.with_data(data)
    }

    async fn data(&self, def: &boards::Panel, scope: Scope<'_>) -> Result<Data, PrometheusError> {
        let queries = (0..def.queries.len()).map(|index| self.query(def, index, scope));
        let (mut now, mut series) = (vec![], vec![]);
        for answer in try_join_all(queries).await? {
            now.extend(answer.now);
            series.extend(answer.series);
        }
        if def.kind == Kind::State {
            now.sort_by(|a, b| a.name.cmp(&b.name));
        }
        if def.by_container {
            series = fold_containers(series, scope.containers, scope.grid.len);
        } else {
            assign_colors(&mut series);
        }
        Ok(Data {
            now: now.into(),
            series,
            error: None,
        })
    }

    async fn query(
        &self,
        def: &boards::Panel,
        index: usize,
        Scope {
            now, grid, rate, ..
        }: Scope<'_>,
    ) -> Result<Answer, PrometheusError> {
        let query = &def.queries[index];
        let text = if query.query.contains("$rate") {
            Cow::Owned(query.query.replace("$rate", rate))
        } else {
            Cow::Borrowed(&*query.query)
        };
        let instant = async {
            match def.kind {
                Kind::Chart => Ok(vec![]),
                _ => self.instant(&text, &query.legend, now).await,
            }
        };
        let range = async {
            match def.kind {
                Kind::Chart | Kind::Stat => self.range(&text, &query.legend, grid).await,
                _ => Ok(vec![]),
            }
        };
        let (now, mut series) = try_join(instant, range).await?;
        series.sort_by(|a, b| a.name.cmp(&b.name));
        for s in &mut series {
            s.query = index;
        }
        fix_colors(&mut series, def, query);
        Ok(Answer { now, series })
    }
}

struct Answer {
    now: Vec<Reading>,
    series: Vec<Series>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn hanging_prometheus_ends_at_deadline() {
        // Connections are accepted by the system, but never answered
        let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", silent.local_addr().unwrap());
        let prometheus = Prometheus::new(&url).unwrap();
        let boards = boards::Store::open(None).unwrap().get().boards;
        let started = Instant::now();
        let scope = Scope {
            containers: &boards.containers,
            now: 0,
            deadline: started + Duration::from_millis(100),
            grid: grid(0, 3600),
            rate: "240s",
        };
        let rows = join_all(boards.list[0].rows.iter().map(|r| prometheus.row(r, scope))).await;
        assert!(started.elapsed() < Duration::from_secs(5));
        let timeout = PrometheusError::Timeout.to_string();
        let mut panels = rows.iter().flat_map(|row| &row.panels);
        assert!(panels.all(|panel| panel.data.error.as_ref() == Some(&timeout)));
    }
}
