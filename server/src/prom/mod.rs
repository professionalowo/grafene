//! Fragt Prometheus ab und fuellt die Dashboards mit Werten.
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
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

/// Worauf sich alle Abfragen eines Dashboards beziehen
#[derive(Clone, Copy)]
struct Scope<'a> {
    containers: &'a [Container],
    now: i64,
    grid: Grid,
}

impl Prometheus {
    pub async fn board(&self, def: &boards::Board, containers: &[Container], range: u32) -> Board {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        let scope = Scope {
            containers,
            now,
            grid: grid(now, range),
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
        let data = self.data(def, scope).await.unwrap_or_else(|error| {
            eprintln!("Panel \"{}\": {error}", def.title);
            Data {
                error: Some(error.to_string()),
                ..Data::default()
            }
        });
        Panel {
            kind: def.kind,
            title: def.title.clone(),
            desc: def.desc.clone(),
            size: def.size(),
            unit: def.unit,
            decimals: def.decimals,
            min: def.min,
            max: def.max,
            steps: def.steps(),
            stacked: def.stacked,
            by_container: def.by_container,
            data,
        }
    }

    /// Fuehrt die Ergebnisse aller Abfragen eines Panels zusammen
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

    /// Holt nur, was die Art des Panels braucht: aktuelle Werte, Verlauf oder beides
    async fn query(
        &self,
        def: &boards::Panel,
        index: usize,
        Scope { now, grid, .. }: Scope<'_>,
    ) -> Result<Answer, PrometheusError> {
        let query = &def.queries[index];
        let text = query.query.replace("$rate", &rate_window(grid));
        let instant = async {
            match def.kind {
                Kind::Chart => Ok(Box::default()),
                _ => self.instant(&text, &query.legend, now).await,
            }
        };
        let range = async {
            match def.kind {
                Kind::Chart | Kind::Stat => self.range(&text, &query.legend, grid).await,
                _ => Ok(Box::default()),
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

/// Ergebnis einer einzelnen Abfrage
struct Answer {
    now: Box<[Reading]>,
    series: Box<[Series]>,
}
