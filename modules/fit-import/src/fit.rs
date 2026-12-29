//! FIT (soubor z hodinek): souhrn `session`, body `record`, kola `lap`.
use crate::parsed::{activity_type, Lap, Parsed, Point};
use anyhow::{anyhow, bail, Result};
use chrono::{DateTime, Local};
use fitparser::{profile::MesgNum, FitDataRecord, Value};
use std::collections::HashMap;

/// Je to FIT? Hlavička má na bajtech 8–11 „.FIT“.
pub fn is_fit(bytes: &[u8]) -> bool {
    bytes.len() > 12 && &bytes[8..12] == b".FIT"
}

fn num(v: &Value) -> Option<f64> {
    let f = match v {
        Value::Byte(x) | Value::Enum(x) | Value::UInt8(x) | Value::UInt8z(x) => *x as f64,
        Value::SInt8(x) => *x as f64,
        Value::SInt16(x) => *x as f64,
        Value::UInt16(x) | Value::UInt16z(x) => *x as f64,
        Value::SInt32(x) => *x as f64,
        Value::UInt32(x) | Value::UInt32z(x) => *x as f64,
        Value::SInt64(x) => *x as f64,
        Value::UInt64(x) | Value::UInt64z(x) => *x as f64,
        Value::Float32(x) => *x as f64,
        Value::Float64(x) => *x,
        Value::String(s) => s.trim().parse().ok()?,
        _ => return None,
    };
    f.is_finite().then_some(f)
}

/// Pole zprávy podle jména.
struct Msg<'a>(HashMap<&'a str, &'a Value>);

impl<'a> Msg<'a> {
    fn new(r: &'a FitDataRecord) -> Self {
        Msg(r.fields().iter().map(|f| (f.name(), f.value())).collect())
    }
    fn f(&self, names: &[&str]) -> Option<f64> {
        names.iter().find_map(|n| self.0.get(n).and_then(|v| num(v)))
    }
    fn time(&self, name: &str) -> Option<DateTime<Local>> {
        match self.0.get(name)? {
            Value::Timestamp(t) => Some(*t),
            _ => None,
        }
    }
    fn text(&self, name: &str) -> String {
        match self.0.get(name) {
            Some(Value::String(s)) => s.clone(),
            Some(v) => num(v).map(|n| format!("{n}")).unwrap_or_default(),
            None => String::new(),
        }
    }
}

/// Poloha v semicircles (FIT) → stupně; neplatná (0x7FFFFFFF) = None.
fn deg(v: Option<f64>) -> Option<f64> {
    v.filter(|x| x.abs() < 2_147_483_647.0).map(|x| x * 180.0 / 2_147_483_648.0).filter(|d| d.abs() <= 180.0)
}

pub fn parse(bytes: &[u8]) -> Result<Parsed> {
    let recs = fitparser::from_bytes(bytes).map_err(|e| anyhow!(peaka_core::trf!("FIT nejde přečíst: {e}")))?;
    let session = recs.iter().find(|r| r.kind() == MesgNum::Session).map(Msg::new);
    let records: Vec<Msg> = recs.iter().filter(|r| r.kind() == MesgNum::Record).map(Msg::new).collect();
    let laps: Vec<Msg> = recs.iter().filter(|r| r.kind() == MesgNum::Lap).map(Msg::new).collect();
    let t0 = session
        .as_ref()
        .and_then(|s| s.time("start_time"))
        .or_else(|| records.iter().find_map(|r| r.time("timestamp")))
        .ok_or_else(|| anyhow!(peaka_core::tr!("FIT nemá čas začátku (session ani záznamy)")))?;
    if session.is_none() && records.is_empty() {
        bail!(peaka_core::tr!("FIT neobsahuje aktivitu (žádná session ani záznamy)"));
    }
    let points: Vec<Point> = records
        .iter()
        .filter_map(|r| {
            let t = (r.time("timestamp")? - t0).num_milliseconds() as f64 / 1000.0;
            Some(Point {
                t,
                hr: r.f(&["heart_rate"]).filter(|h| *h > 0.0),
                speed: r.f(&["enhanced_speed", "speed"]),
                ele: r.f(&["enhanced_altitude", "altitude"]),
                cad: r.f(&["cadence"]),
                dist: r.f(&["distance"]),
                lat: deg(r.f(&["position_lat"])),
                lon: deg(r.f(&["position_long"])),
            })
        })
        .filter(|p| p.t >= 0.0)
        .collect();
    let laps: Vec<Lap> = laps
        .iter()
        .map(|l| {
            let dur = l.f(&["total_timer_time", "total_elapsed_time"]);
            let dist = l.f(&["total_distance"]);
            Lap {
                start_offset_s: l.time("start_time").map(|t| (t - t0).num_milliseconds() as f64 / 1000.0).unwrap_or(0.0).max(0.0),
                distance_m: dist,
                duration_s: dur,
                avg_hr: l.f(&["avg_heart_rate"]),
                max_hr: l.f(&["max_heart_rate"]),
                avg_speed: l.f(&["enhanced_avg_speed", "avg_speed"]).or(match (dist, dur) {
                    (Some(d), Some(t)) if t > 0.0 => Some(d / t),
                    _ => None,
                }),
                intensity: Some(l.text("intensity").to_uppercase()).filter(|s| !s.is_empty() && s.chars().any(|c| c.is_alphabetic())),
                avg_cadence: l.f(&["avg_running_cadence", "avg_cadence"]),
            }
        })
        .collect();
    let s = session.as_ref();
    let typ = activity_type(&s.map(|s| s.text("sport")).unwrap_or_default(), &s.map(|s| s.text("sub_sport")).unwrap_or_default()).to_string();
    let mut p = Parsed {
        start: t0.naive_local(),
        name: format!("{} ze souboru", crate::type_label(&typ)),
        typ,
        distance_m: s.and_then(|s| s.f(&["total_distance"])).filter(|d| *d > 0.0),
        duration_s: s.and_then(|s| s.f(&["total_timer_time", "total_elapsed_time"])).filter(|d| *d > 0.0),
        avg_hr: s.and_then(|s| s.f(&["avg_heart_rate"])),
        max_hr: s.and_then(|s| s.f(&["max_heart_rate"])),
        elevation_m: s.and_then(|s| s.f(&["total_ascent"])),
        kcal: s.and_then(|s| s.f(&["total_calories"])),
        points,
        laps,
    };
    p.fill_from_points();
    Ok(p)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// FIT CRC-16 (podle specifikace FIT SDK).
    fn crc(data: &[u8]) -> u16 {
        const T: [u16; 16] = [0x0000, 0xCC01, 0xD801, 0x1400, 0xF001, 0x3C00, 0x2800, 0xE401, 0xA001, 0x6C00, 0x7800, 0xB401, 0x5000, 0x9C01, 0x8801, 0x4400];
        let mut c: u16 = 0;
        for &b in data {
            let mut tmp = T[(c & 0xF) as usize];
            c = (c >> 4) & 0x0FFF;
            c = c ^ tmp ^ T[(b & 0xF) as usize];
            tmp = T[(c & 0xF) as usize];
            c = (c >> 4) & 0x0FFF;
            c = c ^ tmp ^ T[((b >> 4) & 0xF) as usize];
        }
        c
    }

    /// Pole: (číslo pole, velikost, základní typ, hodnota).
    type F = (u8, u8, u8, u64);

    fn msg(out: &mut Vec<u8>, local: u8, global: u16, fields: &[F]) {
        out.push(0x40 | local);
        out.extend([0, 0]);
        out.extend(global.to_le_bytes());
        out.push(fields.len() as u8);
        for (n, s, t, _) in fields {
            out.extend([*n, *s, *t]);
        }
        out.push(local);
        for (_, s, _, v) in fields {
            out.extend(&v.to_le_bytes()[..*s as usize]);
        }
    }

    /// Syntetický FIT: běh 2 km za 10 min, 3 záznamy, 2 kola. FIT čas = sekundy od 1989-12-31 UTC.
    pub(crate) fn sample() -> Vec<u8> {
        const START: u64 = 1_100_000_000;
        let semi = |deg: f64| (deg * 2_147_483_648.0 / 180.0) as i32 as u32 as u64;
        let mut d = vec![];
        msg(&mut d, 0, 0, &[(0, 1, 0x00, 4), (4, 4, 0x86, START)]); // file_id: activity
        for (i, (t, dist, hr, lat)) in [(0u64, 0u64, 120u64, 50.0), (300, 100_000, 150, 50.009), (600, 200_000, 160, 50.018)].iter().enumerate() {
            let _ = i;
            msg(
                &mut d,
                1,
                20,
                &[
                    (253, 4, 0x86, START + t),
                    (0, 4, 0x85, semi(*lat)),
                    (1, 4, 0x85, semi(14.0)),
                    (3, 1, 0x02, *hr),
                    (5, 4, 0x86, *dist),
                    (6, 2, 0x84, 3333),
                    (2, 2, 0x84, ((300.0 + 500.0) * 5.0) as u64 + t / 60),
                    (4, 1, 0x02, 85),
                ],
            );
        }
        for (k, off) in [0u64, 300].iter().enumerate() {
            let _ = k;
            msg(
                &mut d,
                2,
                19,
                &[(253, 4, 0x86, START + off + 300), (2, 4, 0x86, START + off), (8, 4, 0x86, 300_000), (9, 4, 0x86, 100_000), (15, 1, 0x02, 140 + off / 30), (16, 1, 0x02, 155)],
            );
        }
        msg(
            &mut d,
            3,
            18,
            &[
                (253, 4, 0x86, START + 600),
                (2, 4, 0x86, START),
                (5, 1, 0x00, 1),
                (6, 1, 0x00, 0),
                (8, 4, 0x86, 600_000),
                (9, 4, 0x86, 200_000),
                (16, 1, 0x02, 145),
                (17, 1, 0x02, 160),
                (22, 2, 0x84, 12),
                (11, 2, 0x84, 150),
            ],
        );
        let mut h = vec![14u8, 0x10];
        h.extend(2093u16.to_le_bytes());
        h.extend((d.len() as u32).to_le_bytes());
        h.extend(b".FIT");
        let hc = crc(&h);
        h.extend(hc.to_le_bytes());
        h.extend(&d);
        let c = crc(&h);
        h.extend(c.to_le_bytes());
        h
    }

    #[test]
    fn beh_z_fit() {
        let b = sample();
        assert!(is_fit(&b));
        let p = parse(&b).unwrap();
        assert_eq!(p.typ, "running");
        assert_eq!((p.distance_m, p.duration_s), (Some(2000.0), Some(600.0)));
        assert_eq!((p.avg_hr, p.max_hr, p.elevation_m, p.kcal), (Some(145.0), Some(160.0), Some(12.0), Some(150.0)));
        assert_eq!(p.points.len(), 3);
        assert_eq!(p.points[1].t, 300.0);
        assert_eq!(p.points[1].dist, Some(1000.0));
        assert!((p.points[0].lat.unwrap() - 50.0).abs() < 1e-6 && (p.points[0].lon.unwrap() - 14.0).abs() < 1e-6);
        assert_eq!(p.points[0].speed, Some(3.333));
        assert_eq!(p.laps.len(), 2);
        assert_eq!((p.laps[1].start_offset_s, p.laps[1].distance_m, p.laps[1].duration_s), (300.0, Some(1000.0), Some(300.0)));
        assert_eq!(p.laps[0].avg_speed.map(|s| (s * 1000.0).round()), Some(3333.0));
        let unix = 631_065_600 + 1_100_000_000;
        assert_eq!(p.start, DateTime::from_timestamp(unix, 0).unwrap().with_timezone(&Local).naive_local());
        let mut bad = b.clone();
        let n = bad.len();
        bad[n - 5] ^= 0xFF;
        assert!(parse(&bad).is_err(), "poškozený soubor");
    }
}
