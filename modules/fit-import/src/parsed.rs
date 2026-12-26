//! Společný výsledek čtení souboru (FIT i GPX).
use chrono::NaiveDateTime;

/// Bod časové řady. `t` = sekundy od začátku, `speed` m/s, `dist` kumulativně v m.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Point {
    pub t: f64,
    pub hr: Option<f64>,
    pub speed: Option<f64>,
    pub ele: Option<f64>,
    pub cad: Option<f64>,
    pub dist: Option<f64>,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Lap {
    pub start_offset_s: f64,
    pub distance_m: Option<f64>,
    pub duration_s: Option<f64>,
    pub avg_hr: Option<f64>,
    pub max_hr: Option<f64>,
    pub avg_speed: Option<f64>,
    pub intensity: Option<String>,
    pub avg_cadence: Option<f64>,
}

/// Aktivita ze souboru. `start` je místní čas.
#[derive(Debug, Clone, PartialEq)]
pub struct Parsed {
    pub start: NaiveDateTime,
    pub typ: String,
    pub name: String,
    pub distance_m: Option<f64>,
    pub duration_s: Option<f64>,
    pub avg_hr: Option<f64>,
    pub max_hr: Option<f64>,
    pub elevation_m: Option<f64>,
    pub kcal: Option<f64>,
    pub points: Vec<Point>,
    pub laps: Vec<Lap>,
}

impl Parsed {
    /// Doplní z časové řady, co souhrn nemá: vzdálenost, čas, tep, převýšení.
    pub fn fill_from_points(&mut self) {
        let p = &self.points;
        if p.is_empty() {
            return;
        }
        if self.duration_s.is_none() {
            self.duration_s = p.last().map(|x| x.t).filter(|t| *t > 0.0);
        }
        if self.distance_m.is_none() {
            self.distance_m = p.iter().rev().find_map(|x| x.dist).filter(|d| *d > 0.0);
        }
        let hrs: Vec<f64> = p.iter().filter_map(|x| x.hr).filter(|h| *h > 0.0).collect();
        if self.avg_hr.is_none() && !hrs.is_empty() {
            self.avg_hr = Some((hrs.iter().sum::<f64>() / hrs.len() as f64).round());
        }
        if self.max_hr.is_none() {
            self.max_hr = hrs.iter().copied().reduce(f64::max);
        }
        if self.elevation_m.is_none() {
            self.elevation_m = ascent(&p.iter().filter_map(|x| x.ele).collect::<Vec<_>>());
        }
    }
}

/// Celkové stoupání s tolerancí 3 m (šum výškoměru ani GPS se nesčítá).
pub fn ascent(ele: &[f64]) -> Option<f64> {
    let mut it = ele.iter().copied();
    let mut base = it.next()?;
    let mut up = 0.0;
    for e in it {
        if e > base + 3.0 {
            up += e - base;
            base = e;
        } else if e < base {
            base = e;
        }
    }
    Some(up.round())
}

/// Vzdálenost dvou bodů na Zemi v metrech (haversine).
pub fn haversine(a: (f64, f64), b: (f64, f64)) -> f64 {
    let r = 6_371_000.0;
    let (la1, la2) = (a.0.to_radians(), b.0.to_radians());
    let (dla, dlo) = ((b.0 - a.0).to_radians(), (b.1 - a.1).to_radians());
    let h = (dla / 2.0).sin().powi(2) + la1.cos() * la2.cos() * (dlo / 2.0).sin().powi(2);
    2.0 * r * h.sqrt().asin()
}

/// Typ aktivity runlabu z popisu sportu (FIT `sport`/`sub_sport`, GPX `type`).
pub fn activity_type(sport: &str, sub: &str) -> &'static str {
    let (s, sub) = (sport.to_lowercase(), sub.to_lowercase());
    if s.contains("run") || s == "1" {
        return match sub.as_str() {
            x if x.contains("trail") => "trail_running",
            x if x.contains("treadmill") => "treadmill_running",
            _ => "running",
        };
    }
    match s.as_str() {
        x if x.contains("cycl") || x.contains("bik") || x == "2" => "cycling",
        x if x.contains("swim") || x == "5" => "swimming",
        x if x.contains("hik") || x == "17" => "hiking",
        x if x.contains("walk") || x == "11" => "walking",
        x if x.contains("strength") || x.contains("training") && sub.contains("strength") => "strength_training",
        _ => "other",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stoupani_a_vzdalenost() {
        assert_eq!(ascent(&[100.0, 101.0, 99.0, 104.0, 103.0, 110.0]), Some(12.0), "99→104 a 103→110, výkyv o 1 m se nepočítá");
        assert_eq!(ascent(&[100.0, 102.0, 100.0, 102.0]), Some(0.0), "šum do 3 m se nepočítá");
        assert_eq!(ascent(&[]), None);
        let d = haversine((50.0, 14.0), (50.01, 14.0));
        assert!((d - 1112.0).abs() < 2.0, "{d}");
        assert_eq!(activity_type("running", "trail"), "trail_running");
        assert_eq!(activity_type("Running", ""), "running");
        assert_eq!(activity_type("cycling", "road"), "cycling");
        assert_eq!(activity_type("", ""), "other");
    }
}
