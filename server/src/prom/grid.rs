//! Die gemeinsame Zeitachse aller Verlaeufe eines Dashboards.
use grafene_shared::Grid;

const SCRAPE_INTERVAL: i64 = 60;
const MAX_POINTS: i64 = 400;

pub(super) fn grid(now: i64, range: u32) -> Grid {
    let range = i64::from(range);
    // Auf ganze Abfrageintervalle gerundet, sonst springen die Kurven bei jeder Aktualisierung
    let step = (range / MAX_POINTS / SCRAPE_INTERVAL + 1) * SCRAPE_INTERVAL;
    let end = now / step * step;
    let len = range / step + 1;
    Grid {
        start: end - (len - 1) * step,
        step,
        len: len as usize,
    }
}

/// Wie $__rate_interval bei Grafana: mindestens vier Messungen
pub(super) fn rate_window(grid: Grid) -> String {
    let seconds = (grid.step + SCRAPE_INTERVAL).max(4 * SCRAPE_INTERVAL);
    format!("{seconds}s")
}

#[cfg(test)]
mod tests {
    use super::*;
    use grafene_shared::RANGES;

    #[test]
    fn zeitachse() {
        for (range, _) in RANGES {
            let now = 1_798_501_909;
            let g = grid(now, range);
            let end = g.end();
            assert_eq!(g.step % SCRAPE_INTERVAL, 0);
            assert!(end <= now && now - end < g.step);
            assert!(g.len as i64 <= MAX_POINTS + 1 && g.len > 50);
        }
    }
}
