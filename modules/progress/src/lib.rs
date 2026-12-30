//! Modul `progress` (#24): vývoj výkonnosti.
//!
//! Jen pohled nad aktivitami a profilem. Ukazuje predikce závodních časů z Garminu (`pred_*` v profilu,
//! s historií) vedle osobních rekordů a temp z dotazníku trenérky, VO2max z aktivit, tempo běhů
//! v aerobním pásmu tepu (Z2 z laktátového testu platného v den běhu, bez testu 70–80 % maxima)
//! po měsících, měsíční objem a dlouhé běhy.
use anyhow::Result;
use axum::{
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Json, Response},
    routing::get,
    Router,
};
use chrono::{Datelike, Duration, Local, NaiveDate};
use polars::prelude::*;
use peaka_core::{
    module::{Capability, Card, Manifest, Module, NavEntry},
    runtime::Runtime,
    schema::{ACTIVITIES, HEALTH_DAILY, PROFILE},
    web::{col_f64, col_str, hms},
    zones::{Band, Timeline},
};
use serde::Serialize;
use std::{collections::BTreeMap, sync::Arc};

pub const ID: &str = "progress";

static MANIFEST: Manifest = Manifest {
    id: ID,
    name: peaka_core::tr!("Vývoj výkonnosti"),
    description: peaka_core::tr!("Predikce časů (Garmin a dotazník), VO2max, tempo na stejném tepu, měsíční objem a dlouhé běhy."),
    version: 1,
    capabilities: &[Capability::View],
    config: &[],
    permissions: &["progress:read"],
    nav: &[NavEntry { label: peaka_core::tr!("Výkonnost"), path: "", place: peaka_core::module::NavPlace::Analysis, icon: "trending-up" }],
    default_enabled: true,
};

const RUN_TYPES: &[&str] = &["running", "trail_running", "treadmill_running", "track_running"];
/// Od kolika km je běh dlouhý.
pub const LONG_KM: f64 = 15.0;
/// Kolik měsíců zpět ukazují přehledy.
pub const MONTHS: usize = 12;

/// Vzdálenosti predikcí: klíč Garminu v profilu, klíč PB a tempa z dotazníku, popisek.
const DISTANCES: &[(&str, &str, &str, &str)] = &[
    ("pred_5k", "pb_5-km", "pace_t5", "5 km"),
    ("pred_10k", "pb_10-km", "pace_t10", "10 km"),
    ("pred_half", "pb_pulmaraton", "pace_thalf", peaka_core::tr!("půlmaraton")),
    ("pred_marathon", "pb_maraton", "pace_tmar", peaka_core::tr!("maraton")),
];

#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub date: NaiveDate,
    pub distance_m: f64,
    pub duration_s: f64,
    pub avg_hr: Option<f64>,
    pub vo2max: Option<f64>,
}

fn date(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s.get(..10)?, "%Y-%m-%d").ok()
}

/// Běhy s délkou i časem, vzestupně podle data.
pub fn runs(rt: &Runtime) -> Result<Vec<Run>> {
    let Some(df) = rt.store.read(&ACTIVITIES)? else { return Ok(vec![]) };
    let (d, ty) = (col_str(&df, "date"), col_str(&df, "type"));
    let (dist, dur, hr, vo2) = (col_f64(&df, "distance_m"), col_f64(&df, "duration_s"), col_f64(&df, "avg_hr"), col_f64(&df, "vo2max"));
    let mut out: Vec<Run> = (0..df.height())
        .filter(|i| RUN_TYPES.contains(&ty[*i].as_str()))
        .filter_map(|i| {
            Some(Run {
                date: date(&d[i])?,
                distance_m: dist[i].filter(|v| *v > 0.0)?,
                duration_s: dur[i].filter(|v| *v > 0.0)?,
                avg_hr: hr[i].filter(|v| *v > 30.0),
                vo2max: vo2[i].filter(|v| *v > 10.0),
            })
        })
        .collect();
    out.sort_by_key(|r| r.date);
    Ok(out)
}

/// Historie profilu: klíč → [(platnost od, hodnota)] vzestupně; řetězce bez uvozovek.
pub fn profile_history(rt: &Runtime) -> BTreeMap<String, Vec<(NaiveDate, String)>> {
    let mut out: BTreeMap<String, Vec<(NaiveDate, String)>> = BTreeMap::new();
    let Ok(Some(df)) = rt.store.read(&PROFILE) else { return out };
    let Ok(df) = df.lazy().sort(["valid_from"], Default::default()).collect() else { return out };
    for ((k, from), v) in col_str(&df, "key").into_iter().zip(col_str(&df, "valid_from")).zip(col_str(&df, "value_json")) {
        let Some(from) = date(&from) else { continue };
        let t = v.trim();
        let v = if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') { t[1..t.len() - 1].to_string() } else { t.to_string() };
        out.entry(k).or_default().push((from, v));
    }
    out
}

fn latest<'a>(h: &'a BTreeMap<String, Vec<(NaiveDate, String)>>, k: &str) -> Option<&'a str> {
    h.get(k)?.last().map(|(_, v)| v.as_str())
}

/// Měsíce od nejstaršího po aktuální (`YYYY-MM`).
pub fn months_back(today: NaiveDate, n: usize) -> Vec<String> {
    let (mut y, mut m) = (today.year(), today.month() as i32);
    let mut out = vec![];
    for _ in 0..n {
        out.push(format!("{y}-{m:02}"));
        m -= 1;
        if m == 0 {
            m = 12;
            y -= 1;
        }
    }
    out.reverse();
    out
}

fn month_of(d: NaiveDate) -> String {
    format!("{}-{:02}", d.year(), d.month())
}

/// Po měsících: km, počet dlouhých běhů, nejdelší běh v km.
pub fn monthly_volume(runs: &[Run], months: &[String]) -> Vec<(f64, usize, f64)> {
    months
        .iter()
        .map(|m| {
            let rs: Vec<&Run> = runs.iter().filter(|r| &month_of(r.date) == m).collect();
            let km: f64 = rs.iter().map(|r| r.distance_m / 1000.0).sum();
            let long = rs.iter().filter(|r| r.distance_m / 1000.0 >= LONG_KM).count();
            let max = rs.iter().map(|r| r.distance_m / 1000.0).fold(0.0, f64::max);
            (km, long, max)
        })
        .collect()
}

/// Průměrné tempo (s/km, vážené vzdáleností) běhů v aerobním pásmu po měsících; `None` bez takových běhů.
/// `band` dává pásmo (od, do) platné v den běhu, takže po novém laktátovém testu se počítá podle nového.
pub fn pace_at_hr(runs: &[Run], months: &[String], band: impl Fn(NaiveDate) -> (f64, f64)) -> Vec<Option<f64>> {
    months
        .iter()
        .map(|m| {
            let (dist, time) = runs
                .iter()
                .filter(|r| &month_of(r.date) == m)
                .filter(|r| {
                    let (lo, hi) = band(r.date);
                    r.avg_hr.is_some_and(|h| h >= lo && h < hi)
                })
                .fold((0.0, 0.0), |(d, t), r| (d + r.distance_m, t + r.duration_s));
            (dist > 0.0).then_some(time / (dist / 1000.0))
        })
        .collect()
}

pub fn pace_str(sec_per_km: f64) -> String {
    let s = sec_per_km.round() as i64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// Poslední známý VO2max ke dni (z aktivit).
pub fn vo2_at(runs: &[Run], day: NaiveDate) -> Option<f64> {
    runs.iter().rev().find(|r| r.date <= day && r.vo2max.is_some()).and_then(|r| r.vo2max)
}

#[derive(Serialize)]
pub struct Prediction {
    pub label: &'static str,
    pub now_s: Option<f64>,
    /// Predikce před 3 měsíci.
    pub then_s: Option<f64>,
    /// Osobní rekord z dotazníku (text, jak ho trenérka zapsala).
    pub pb: Option<String>,
    /// Tempo od trenérky (text min/km).
    pub coach_pace: Option<String>,
    /// Historie predikce: (datum, sekundy).
    pub history: Vec<(String, f64)>,
}

#[derive(Serialize)]
pub struct Month {
    pub month: String,
    pub km: f64,
    pub long_runs: usize,
    pub longest_km: f64,
    /// Průměrné tempo (s/km) běhů v aerobním pásmu tepu.
    pub aerobic_pace: Option<f64>,
}

/// Data stránky pro webovou aplikaci (`GET /m/progress/data`).
#[derive(Serialize)]
pub struct Data {
    pub predictions: Vec<Prediction>,
    pub vo2max: Option<f64>,
    pub vo2max_3m: Option<f64>,
    /// VO2max z běhů za poslední rok: (datum, hodnota).
    pub vo2_history: Vec<(String, f64)>,
    /// Aerobní pásmo platné dnes (Z2 z laktátového testu, jinak 70–80 % max. tepu) a jeho původ.
    pub aerobic_band: Band,
    /// Bylo pásmo v posledních měsících různé (nový test)? Pak se každý běh počítá podle svého dne.
    pub band_changed: bool,
    pub long_km: f64,
    pub months: Vec<Month>,
    /// Endurance a hill score podle Garminu za poslední rok, jedna hodnota týdně (#247).
    pub scores: Vec<Score>,
    /// Laktátový práh v čase: (platnost od, tep, tempo s/km), z profilu sportovce (#247).
    pub lt_history: Vec<(String, Option<f64>, Option<f64>)>,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Score {
    pub date: String,
    pub endurance: Option<f64>,
    pub hill: Option<f64>,
}

/// Denní hodnoty sloupce zdraví od `from` (datum → hodnota).
fn health_series(rt: &Runtime, col: &str, from: NaiveDate) -> BTreeMap<NaiveDate, f64> {
    let Ok(Some(df)) = rt.store.read(&HEALTH_DAILY) else { return BTreeMap::new() };
    col_str(&df, "date").into_iter().zip(col_f64(&df, col)).filter_map(|(d, v)| Some((date(&d)?, v?))).filter(|(d, _)| *d >= from).collect()
}

/// Skóre po týdnech: poslední den každého týdne (ISO), který má aspoň jedno skóre.
pub fn weekly_scores(endurance: &BTreeMap<NaiveDate, f64>, hill: &BTreeMap<NaiveDate, f64>) -> Vec<Score> {
    let days: std::collections::BTreeSet<NaiveDate> = endurance.keys().chain(hill.keys()).copied().collect();
    let mut by_week: BTreeMap<(i32, u32), NaiveDate> = BTreeMap::new();
    for d in days {
        by_week.insert((d.iso_week().year(), d.iso_week().week()), d);
    }
    by_week.into_values().map(|d| Score { date: d.to_string(), endurance: endurance.get(&d).copied(), hill: hill.get(&d).copied() }).collect()
}

/// Laktátový práh v čase ze dvou klíčů profilu: každá změna tepu nebo tempa je bod s posledními známými hodnotami.
pub fn lt_history(h: &BTreeMap<String, Vec<(NaiveDate, String)>>) -> Vec<(String, Option<f64>, Option<f64>)> {
    let get = |k: &str| h.get(k).cloned().unwrap_or_default();
    let (hr, pace) = (get("athlete.lt_hr"), get("athlete.lt_pace_s"));
    let days: std::collections::BTreeSet<NaiveDate> = hr.iter().chain(pace.iter()).map(|(d, _)| *d).collect();
    let at = |s: &[(NaiveDate, String)], d: NaiveDate| s.iter().rev().find(|(f, _)| *f <= d).and_then(|(_, v)| v.parse::<f64>().ok());
    let mut out: Vec<(String, Option<f64>, Option<f64>)> = vec![];
    for d in days {
        let p = (at(&hr, d), at(&pace, d));
        if out.last().is_none_or(|l| (l.1, l.2) != p) {
            out.push((d.to_string(), p.0, p.1));
        }
    }
    out
}

/// VO2max od `from`, nejvýš jedna hodnota za den (poslední běh dne), vzestupně podle data (#173).
pub fn vo2_daily(runs: &[Run], from: NaiveDate) -> Vec<(String, f64)> {
    let days: BTreeMap<NaiveDate, f64> = runs.iter().filter(|r| r.date >= from).filter_map(|r| Some((r.date, r.vo2max?))).collect();
    days.into_iter().map(|(d, v)| (d.to_string(), v)).collect()
}

pub fn data(rt: &Runtime, today: NaiveDate) -> Result<Data> {
    let runs = runs(rt)?;
    let h = profile_history(rt);
    let tl = Timeline::load(rt);
    let ago = today - Duration::days(91);
    let num = |s: &str| s.parse::<f64>().ok();
    let predictions = DISTANCES
        .iter()
        .map(|(pred, pb, pace, label)| {
            let hist = h.get(*pred).cloned().unwrap_or_default();
            let pb_v = h.get(*pb).and_then(|v| v.last()).map(|(_, s)| s.clone()).unwrap_or_default();
            let pb_time = pb_v.split("\"time\":").nth(1).map(|s| s.trim().trim_start_matches('"').split('"').next().unwrap_or("").to_string());
            Prediction {
                label,
                now_s: hist.last().and_then(|(_, s)| num(s)),
                then_s: hist.iter().rev().find(|(d, _)| *d <= ago).and_then(|(_, s)| num(s)),
                pb: Some(pb_time.unwrap_or(pb_v)).filter(|s| !s.is_empty()),
                coach_pace: latest(&h, pace).map(str::to_string),
                history: hist.iter().filter_map(|(d, s)| Some((d.to_string(), num(s)?))).collect(),
            }
        })
        .collect();
    let year_ago = today - Duration::days(365);
    let months = months_back(today, MONTHS);
    let band_at = |d: NaiveDate| {
        let b = tl.aerobic(&d.to_string());
        (b.lo, b.hi)
    };
    let paces = pace_at_hr(&runs, &months, band_at);
    let first = months.first().and_then(|m| NaiveDate::parse_from_str(&format!("{m}-01"), "%Y-%m-%d").ok()).unwrap_or(today);
    let band_changed = band_at(first) != band_at(today);
    let vol = monthly_volume(&runs, &months);
    // VO2max z běhů; bez nich denní hodnota z Garminu (training status, #247). Zdroje se nemíchají,
    // odhad z běhu a denní hodnota se můžou lišit a graf by kmital.
    let mut vo2 = vo2_daily(&runs, year_ago);
    if vo2.is_empty() {
        vo2 = health_series(rt, "vo2max", year_ago).into_iter().map(|(d, v)| (d.to_string(), v)).collect();
    }
    Ok(Data {
        scores: weekly_scores(&health_series(rt, "endurance_score", year_ago), &health_series(rt, "hill_score", year_ago)),
        lt_history: lt_history(&h),
        predictions,
        vo2max: vo2_at(&runs, today),
        vo2max_3m: vo2_at(&runs, ago),
        vo2_history: vo2,
        aerobic_band: tl.aerobic(&today.to_string()),
        band_changed,
        long_km: LONG_KM,
        months: months
            .iter()
            .zip(vol)
            .zip(paces)
            .map(|((m, (km, long_runs, longest_km)), aerobic_pace)| Month { month: m.clone(), km, long_runs, longest_km, aerobic_pace })
            .collect(),
    })
}

async fn data_route(State(rt): State<Arc<Runtime>>) -> Response {
    match data(&rt, Local::now().date_naive()) {
        Ok(d) => Json(d).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")).into_response(),
    }
}

pub struct Progress;

impl Module for Progress {
    fn manifest(&self) -> &'static Manifest {
        &MANIFEST
    }

    fn router(&self, rt: Arc<Runtime>) -> Option<Router> {
        Some(Router::new().route("/data", get(data_route)).with_state(rt))
    }

    fn cards(&self, rt: &Runtime) -> Vec<Card> {
        let today = Local::now().date_naive();
        let Some(r) = runs(rt).ok() else { return vec![] };
        let Some(v) = vo2_at(&r, today) else { return vec![] };
        let before = vo2_at(&r, today - chrono::Duration::days(91));
        let (note, tone) = match before {
            Some(b) if (v - b).round() > 0.0 => (peaka_core::trf!("+{d:.0} za 3 měsíce", d = v - b), "ok"),
            Some(b) if (v - b).round() < 0.0 => (peaka_core::trf!("{d:.0} za 3 měsíce", d = v - b), "warn"),
            Some(_) => (peaka_core::tr!("beze změny za 3 měsíce").to_string(), ""),
            None => (peaka_core::tr!("z posledních běhů").to_string(), ""),
        };
        let half = latest(&profile_history(rt), "pred_half").and_then(|s| s.parse::<f64>().ok());
        let note = match half {
            Some(s) => peaka_core::trf!("{note} · půlmaraton {cas}", cas = hms(Some(s))),
            None => note,
        };
        vec![Card {
            module: "",
            title: "VO2max".into(),
            value: format!("{v:.0}"),
            unit: String::new(),
            note,
            tone,
            href: "/m/progress".into(),
            permission: Some("progress:read"),
        }]
    }

}

#[cfg(test)]
mod tests {
    use super::*;
    use peaka_core::store::Store;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }
    fn run(date: NaiveDate, km: f64, pace_s: f64, hr: Option<f64>, vo2: Option<f64>) -> Run {
        Run { date, distance_m: km * 1000.0, duration_s: km * pace_s, avg_hr: hr, vo2max: vo2 }
    }

    #[test]
    fn mesice() {
        assert_eq!(months_back(d(2026, 2, 15), 3), ["2025-12", "2026-01", "2026-02"]);
    }

    #[test]
    fn objem_a_tempo_na_tepu() {
        let months = months_back(d(2026, 3, 31), 3);
        let runs = vec![
            run(d(2026, 1, 5), 10.0, 330.0, Some(145.0), Some(50.0)),
            run(d(2026, 1, 20), 18.0, 360.0, Some(150.0), None),
            run(d(2026, 3, 2), 10.0, 300.0, Some(144.0), Some(52.0)),
            run(d(2026, 3, 9), 5.0, 270.0, Some(170.0), None), // mimo pásmo
        ];
        let v = monthly_volume(&runs, &months);
        assert_eq!(v[0], (28.0, 1, 18.0));
        assert_eq!(v[1], (0.0, 0, 0.0));
        let fixed = pace_at_hr(&runs, &months, |_| (140.0, 160.0));
        // leden: (3300 + 6480) s / 28 km
        assert!((fixed[0].unwrap() - 9780.0 / 28.0).abs() < 1e-9);
        assert_eq!(fixed[1], None);
        assert_eq!(fixed[2], Some(300.0), "170 je mimo pásmo");
        // od března nový test s pásmem 145–175: 144 vypadne, 170 se počítá; leden se nemění
        let p = pace_at_hr(&runs, &months, |d| if d < self::d(2026, 3, 1) { (140.0, 160.0) } else { (145.0, 175.0) });
        assert_eq!(p[0], fixed[0]);
        assert_eq!(p[2], Some(270.0));
        assert_eq!(vo2_at(&runs, d(2026, 2, 1)), Some(50.0));
        assert_eq!(vo2_at(&runs, d(2026, 3, 31)), Some(52.0));
        assert_eq!(vo2_at(&runs, d(2025, 12, 31)), None);
        assert_eq!(pace_str(349.3), "5:49");
    }

    #[test]
    fn skore_po_tydnech_a_prah_v_case() {
        let e: BTreeMap<NaiveDate, f64> = [(d(2026, 6, 1), 6000.0), (d(2026, 6, 3), 6010.0), (d(2026, 6, 9), 6050.0)].into();
        let h: BTreeMap<NaiveDate, f64> = [(d(2026, 6, 3), 60.0)].into();
        let s = weekly_scores(&e, &h);
        assert_eq!(s.len(), 2);
        assert_eq!(s[0], Score { date: "2026-06-03".into(), endurance: Some(6010.0), hill: Some(60.0) });
        assert_eq!(s[1].hill, None);
        let mut p: BTreeMap<String, Vec<(NaiveDate, String)>> = BTreeMap::new();
        p.insert("athlete.lt_hr".into(), vec![(d(2026, 1, 1), "170".into()), (d(2026, 3, 1), "172".into())]);
        p.insert("athlete.lt_pace_s".into(), vec![(d(2026, 1, 1), "260".into()), (d(2026, 2, 1), "260".into())]);
        assert_eq!(
            lt_history(&p),
            [("2026-01-01".to_string(), Some(170.0), Some(260.0)), ("2026-03-01".to_string(), Some(172.0), Some(260.0))],
            "beze změny se bod neopakuje"
        );
    }

    #[test]
    fn vo2max_jednou_za_den() {
        let runs = vec![
            run(d(2026, 6, 19), 5.0, 330.0, None, Some(43.0)),
            run(d(2026, 6, 20), 5.0, 330.0, None, Some(44.0)),
            run(d(2026, 6, 20), 8.0, 330.0, None, Some(45.0)),
            run(d(2026, 6, 21), 5.0, 330.0, None, None),
        ];
        assert_eq!(vo2_daily(&runs, d(2026, 6, 1)), [("2026-06-19".to_string(), 43.0), ("2026-06-20".to_string(), 45.0)]);
        assert_eq!(vo2_daily(&runs, d(2026, 6, 20)).len(), 1);
    }

    #[test]
    fn z_tabulek() {
        let dir = std::env::temp_dir().join(format!("peaka-progress-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let rt = Runtime::with_env(Store::open(&dir).unwrap(), vec![Arc::new(Progress)], Box::new(|_| None)).unwrap();
        let today = Local::now().date_naive();
        rt.store
            .upsert(
                &PROFILE,
                df!("athlete_id" => [1i64; 3], "source" => ["garmin-bridge", "garmin-bridge", "sheet"],
                    "key" => ["pred_half", "pred_half", "pb_pulmaraton"],
                    "valid_from" => [(today - Duration::days(120)).to_string(), today.to_string(), "2026-01-01".to_string()],
                    "value_json" => ["7000", "6800", "{\"distance\":\"Půlmaraton\",\"time\":\"1:52:10\",\"pace\":\"5:19\"}"])
                .unwrap(),
            )
            .unwrap();
        rt.store
            .upsert(
                &ACTIVITIES,
                df!("id" => ["a", "b"], "athlete_id" => [1i64, 1], "source" => ["garmin-bridge"; 2], "date" => [today.to_string(), today.to_string()],
                    "type" => ["running", "cycling"], "distance_m" => [10000.0, 30000.0], "duration_s" => [3000.0, 3600.0],
                    "vo2max" => [Some(51.0), Some(60.0)])
                .unwrap(),
            )
            .unwrap();
        let h = profile_history(&rt);
        assert_eq!(latest(&h, "pred_half"), Some("6800"));
        let r = runs(&rt).unwrap();
        assert_eq!(r.len(), 1, "kolo se nepočítá");
        let d = data(&rt, today).unwrap();
        let _ = std::fs::remove_dir_all(dir);
        let half = &d.predictions[2];
        assert_eq!((half.label, half.now_s, half.then_s), ("půlmaraton", Some(6800.0), Some(7000.0)));
        assert_eq!(half.pb.as_deref(), Some("1:52:10"));
        assert_eq!(d.vo2max, Some(51.0));
        assert_eq!(d.months.len(), MONTHS);
    }
}
