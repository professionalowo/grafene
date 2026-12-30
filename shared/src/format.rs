use crate::Unit;
use std::fmt::Write;

fn number(value: f64, decimals: usize, trim: bool) -> String {
    let mut text = String::with_capacity(32);
    let _ = write!(text, "{:.*}", decimals, value.abs());
    let digits = match text.find('.') {
        Some(point) => {
            if trim {
                text.truncate(text.trim_end_matches('0').trim_end_matches('.').len());
            }
            if point < text.len() {
                text.replace_range(point..=point, ",");
            }
            point
        }
        None => text.len(),
    };
    let negative = value < 0.0 && text.bytes().any(|b| matches!(b, b'1'..=b'9'));
    for place in (1..digits).rev().filter(|place| (digits - place) % 3 == 0) {
        text.insert(place, '.');
    }
    if negative {
        text.insert(0, '-');
    }
    text
}

const fn scaled(value: f64, base: f64, units: &[&'static str]) -> (f64, &'static str) {
    let (mut v, mut i) = (value, 0);
    while v.abs() >= base && i + 1 < units.len() {
        v /= base;
        i += 1;
    }
    (v, units[i])
}

pub fn format(value: f64, unit: Unit, decimals: Option<u8>) -> String {
    let (v, suffix) = match unit {
        Unit::Short => (value, ""),
        Unit::Percent => (value, "%"),
        Unit::Celsius => (value, "°C"),
        Unit::PerSec => (value, "/s"),
        Unit::Bytes => scaled(value, 1024.0, &["B", "KiB", "MiB", "GiB", "TiB"]),
        Unit::BytesPerSec => scaled(value, 1000.0, &["B/s", "kB/s", "MB/s", "GB/s"]),
        Unit::BitsPerSec => scaled(value, 1000.0, &["bit/s", "kbit/s", "Mbit/s", "Gbit/s"]),
        Unit::Hertz => scaled(value, 1000.0, &["Hz", "kHz", "MHz", "GHz"]),
        Unit::Seconds => match value.abs() {
            0.0 => (value, "s"),
            a if a < 1e-3 => (value * 1e6, "µs"),
            a if a < 1.0 => (value * 1e3, "ms"),
            a if a < 60.0 => (value, "s"),
            a if a < 3600.0 => (value / 60.0, "min"),
            a if a < 86400.0 => (value / 3600.0, "h"),
            _ => (value / 86400.0, "Tage"),
        },
    };
    let mut text = match decimals {
        Some(_) if v.abs() >= 1000.0 => number(v, 0, false),
        Some(d) => number(v, d.into(), unit == Unit::Short),
        None => {
            let d = match v.abs() {
                a if a >= 100.0 => 0,
                a if a >= 10.0 => 1,
                a if a >= 1.0 => 2,
                _ => 3,
            };
            number(v, d, true)
        }
    };
    if !suffix.is_empty() {
        text.push('\u{a0}');
        text.push_str(suffix);
    }
    text
}

pub fn ticks(data: (f64, f64), min: Option<f64>, max: Option<f64>, unit: Unit) -> Box<[f64]> {
    let lo = min.unwrap_or(data.0);
    let mut hi = max.unwrap_or(data.1);
    if hi <= lo {
        hi = lo + 1.0;
    }
    let raw = (hi - lo) / 4.0;
    let scale = if unit == Unit::Bytes && raw >= 1.0 {
        1024f64.powf(raw.log(1024.0).floor())
    } else {
        1.0
    };
    let power = 10f64.powf((raw / scale).log10().floor());
    let factor = raw / scale / power;
    let nice = [1.0, 2.0, 2.5, 5.0, 10.0]
        .into_iter()
        .find(|n| *n >= factor - 1e-9)
        .unwrap_or(10.0);
    let step = nice * power * scale;
    let first = (lo / step + 1e-9).floor() as i64;
    let last = (hi / step - 1e-9).ceil() as i64;
    (first..=last).map(|i| i as f64 * step).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        assert_eq!(format(123456.0, Unit::Short, Some(1)), "123.456");
        assert_eq!(format(1000.0, Unit::Short, None), "1.000");
        assert_eq!(
            format(1_234_567.0, Unit::Celsius, None),
            "1.234.567\u{a0}°C"
        );
        assert_eq!(format(0.0, Unit::Short, Some(1)), "0");
        assert_eq!(format(-0.0001, Unit::Short, Some(0)), "0");
        assert_eq!(format(-1234.5, Unit::Short, None), "-1.234");
        assert_eq!(format(12.34, Unit::Percent, Some(1)), "12,3\u{a0}%");
        assert_eq!(format(100.0, Unit::Percent, Some(2)), "100,00\u{a0}%");
        assert_eq!(format(1536.0, Unit::Bytes, None), "1,5\u{a0}KiB");
        assert_eq!(format(0.0042, Unit::Seconds, None), "4,2\u{a0}ms");
        assert_eq!(format(7200.0, Unit::Seconds, None), "2\u{a0}h");
        assert_eq!(format(1.8e9, Unit::Hertz, None), "1,8\u{a0}GHz");
    }

    #[test]
    fn axis_ticks() {
        assert_eq!(
            *ticks((0.0, 87.0), Some(0.0), None, Unit::Short),
            [0.0, 25.0, 50.0, 75.0, 100.0]
        );
        assert_eq!(
            ticks((3.0, 60.0), Some(0.0), Some(100.0), Unit::Percent).last(),
            Some(&100.0)
        );
        assert_eq!(
            *ticks((0.0, 0.0), Some(0.0), None, Unit::Short),
            [0.0, 0.25, 0.5, 0.75, 1.0]
        );
        let mib = 1024.0 * 1024.0;
        assert_eq!(
            ticks((0.0, 700.0 * mib), Some(0.0), None, Unit::Bytes)[1],
            200.0 * mib
        );
        let t = ticks((41.0, 58.0), None, None, Unit::Celsius);
        assert!(t[0] <= 41.0 && *t.last().unwrap() >= 58.0);
    }
}
