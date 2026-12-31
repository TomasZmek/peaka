//! Modul `readiness` (#25): zátěž a regenerace.
//!
//! Jen pohled nad aktivitami, denním zdravím a plánem. Zátěž aktivity je TRIMP podle Banistera
//! z průměrného tepu (klidový tep z `health_daily`, maximální z laktátového testu platného v den
//! aktivity, jinak z profilu nebo nejvyšší naměřený, viz `peaka_core::zones::Timeline`);
//! aktivita bez tepu se počítá podle délky jako lehká. Akutní zátěž = průměr 7 dní, chronická = 28 dní,
//! jejich poměr (ACWR) ukazuje, jestli zátěž neroste příliš rychle. Regeneraci ukazují 7denní průměry
//! HRV, klidového tepu a spánku proti 28dennímu základu.
use anyhow::Result;
use axum::{
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Json, Response},
    routing::get,
    Router,
};
use chrono::{Duration, Local, NaiveDate};
use peaka_core::{
    health::by_trust,
    module::{Capability, Card, Manifest, Module, NavEntry},
    runtime::Runtime,
    schema::{ACTIVITIES, ACTIVITY_FEEL, HEALTH_DAILY, PLAN_ENTRIES},
    web::{col_f64, col_str},
    zones::Timeline,
};
use serde::Serialize;
use std::{collections::BTreeMap, sync::Arc};

pub const ID: &str = "readiness";

static MANIFEST: Manifest = Manifest {
    id: ID,
    name: peaka_core::tr!("Zátěž a regenerace"),
    description: peaka_core::tr!("Akutní a chronická zátěž (TRIMP z tepu), HRV, klidový tep, spánek a body battery proti plánu na dnešek a zítřek."),
    version: 1,
    capabilities: &[Capability::View],
    config: &[],
    permissions: &["readiness:read"],
    nav: &[NavEntry { label: peaka_core::tr!("Regenerace"), path: "", place: peaka_core::module::NavPlace::Analysis, icon: "heart-pulse" }],
    default_enabled: true,
};

/// Kolik dní zpět ukazují grafy.
pub const DAYS: i64 = 42;

fn date(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s.get(..10)?, "%Y-%m-%d").ok()
}

/// TRIMP (Banister): minuty × HRR × 0,64·e^(1,92·HRR). Bez tepu lehká zátěž podle délky (HRR 0,5).
pub fn trimp(duration_s: f64, avg_hr: Option<f64>, rest: f64, max: f64) -> f64 {
    let hrr = match avg_hr {
        Some(hr) if max > rest + 20.0 => ((hr - rest) / (max - rest)).clamp(0.0, 1.0),
        _ => 0.5,
    };
    duration_s / 60.0 * hrr * 0.64 * (1.92 * hrr).exp()
}

/// Aktivita pro výpočet zátěže: datum, délka v sekundách, průměrný tep.
pub type Act = (NaiveDate, f64, Option<f64>);

/// Denní zátěž: datum → součet TRIMP; `max` dává max. tep platný v den aktivity.
pub fn daily_load(acts: &[Act], rest: f64, max: impl Fn(NaiveDate) -> f64) -> BTreeMap<NaiveDate, f64> {
    let mut out = BTreeMap::new();
    for (d, dur, hr) in acts {
        *out.entry(*d).or_insert(0.0) += trimp(*dur, *hr, rest, max(*d));
    }
    out
}

/// Průměrná denní zátěž za `days` dní končících dnem `end` (dny bez tréninku = 0).
pub fn avg_load(load: &BTreeMap<NaiveDate, f64>, end: NaiveDate, days: i64) -> f64 {
    load.range(end - Duration::days(days - 1)..=end).map(|(_, v)| v).sum::<f64>() / days as f64
}

/// Poměr akutní/chronické zátěže; `None`, dokud chronická zátěž skoro není.
pub fn acwr(load: &BTreeMap<NaiveDate, f64>, end: NaiveDate) -> Option<f64> {
    let chronic = avg_load(load, end, 28);
    (chronic > 5.0).then(|| avg_load(load, end, 7) / chronic)
}

pub fn acwr_label(v: f64) -> (&'static str, &'static str) {
    match v {
        v if v < 0.8 => (peaka_core::tr!("nízká – zátěž klesá"), "mut"),
        v if v <= 1.3 => (peaka_core::tr!("v pořádku"), "ok"),
        v if v <= 1.5 => (peaka_core::tr!("zvýšená – zátěž roste rychle"), "err"),
        _ => (peaka_core::tr!("vysoká – riziko přetížení"), "err"),
    }
}

/// Průměr hodnot za `days` dní končících dnem `end` (chybějící dny se vynechají).
pub fn avg(series: &BTreeMap<NaiveDate, f64>, end: NaiveDate, days: i64) -> Option<f64> {
    let v: Vec<f64> = series.range(end - Duration::days(days - 1)..=end).map(|(_, v)| *v).collect();
    (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
}

/// Sloupce denního zdraví, které stránka čte (od #247 i fáze spánku, stres, kroky a zátěž podle Garminu).
const HEALTH_COLS: [&str; 23] = [
    "hrv_avg", "rhr", "sleep_s", "sleep_score", "bb_max", "bb_min", "sleep_deep_s", "sleep_rem_s", "sleep_light_s", "sleep_awake_s",
    "resp_sleep", "spo2_sleep", "stress_avg", "stress_high_s", "steps", "im_moderate", "im_vigorous", "load_acute", "load_chronic",
    "load_aer_low", "load_aer_high", "load_anaer", "vo2max",
];

/// Denní zdraví: sloupec → (datum → hodnota), jeden zdroj na den podle pořadí důvěry.
pub fn health(rt: &Runtime) -> Result<BTreeMap<&'static str, BTreeMap<NaiveDate, f64>>> {
    let mut out: BTreeMap<&'static str, BTreeMap<NaiveDate, f64>> = BTreeMap::new();
    let Some(df) = rt.store.read(&HEALTH_DAILY)? else { return Ok(out) };
    let trust = rt.trust();
    let df = by_trust(&df, &trust.iter().map(String::as_str).collect::<Vec<_>>())?;
    let dates: Vec<Option<NaiveDate>> = col_str(&df, "date").iter().map(|d| date(d)).collect();
    for c in HEALTH_COLS {
        let m = out.entry(c).or_default();
        for (d, v) in dates.iter().zip(col_f64(&df, c)) {
            if let (Some(d), Some(v)) = (d, v) {
                m.insert(*d, v);
            }
        }
    }
    Ok(out)
}

/// Session RPE (Foster): den → součet RPE × minut. RPE je u aktivity, jinak u položky plánu s vazbou na ni (#248).
pub fn session_rpe(rt: &Runtime) -> Result<BTreeMap<NaiveDate, f64>> {
    let mut out = BTreeMap::new();
    let Some(acts) = rt.store.read(&ACTIVITIES)? else { return Ok(out) };
    let mut rpe: BTreeMap<String, f64> = BTreeMap::new();
    if let Some(df) = rt.store.read(&PLAN_ENTRIES)? {
        for (a, r) in col_str(&df, "activity_id").into_iter().zip(col_f64(&df, "rpe")) {
            if let (false, Some(r)) = (a.is_empty(), r) {
                rpe.insert(a, r);
            }
        }
    }
    // RPE z hodinek (#325) přebije plán, zápis u aktivity přebije obojí
    for (a, r) in col_str(&acts, "id").into_iter().zip(col_f64(&acts, "garmin_rpe")) {
        if let Some(r) = r {
            rpe.insert(a, r);
        }
    }
    if let Some(df) = rt.store.read(&ACTIVITY_FEEL)? {
        for (a, r) in col_str(&df, "activity_id").into_iter().zip(col_f64(&df, "rpe")) {
            if let Some(r) = r {
                rpe.insert(a, r);
            }
        }
    }
    let (id, d, dur) = (col_str(&acts, "id"), col_str(&acts, "date"), col_f64(&acts, "duration_s"));
    for i in 0..acts.height() {
        if let (Some(r), Some(day), Some(s)) = (rpe.get(&id[i]), date(&d[i]), dur[i].filter(|v| *v > 0.0)) {
            *out.entry(day).or_insert(0.0) += r * s / 60.0;
        }
    }
    Ok(out)
}

/// Skóre ranního check-inu po dnech (0–100) a příznaky nemoci po dnech (jen dny s check-inem).
fn wellness(rt: &Runtime) -> Result<(BTreeMap<NaiveDate, f64>, BTreeMap<NaiveDate, bool>)> {
    let all = peaka_core::wellness::load(rt)?;
    let score = all.iter().filter_map(|c| Some((date(&c.date)?, c.score?))).collect();
    let sick = all.iter().filter_map(|c| Some((date(&c.date)?, c.sick))).collect();
    Ok((score, sick))
}

/// Hlásí nemoc: rozhoduje dnešní check-in; včerejší příznaky platí, jen dokud dnešní chybí (#303).
fn is_sick(sick: &BTreeMap<NaiveDate, bool>, today: NaiveDate) -> bool {
    match sick.get(&today) {
        Some(s) => *s,
        None => sick.get(&(today - Duration::days(1))).copied().unwrap_or(false),
    }
}

fn activities(rt: &Runtime) -> Result<Vec<Act>> {
    let Some(df) = rt.store.read(&ACTIVITIES)? else { return Ok(vec![]) };
    let (d, dur, hr) = (col_str(&df, "date"), col_f64(&df, "duration_s"), col_f64(&df, "avg_hr"));
    Ok((0..df.height()).filter_map(|i| Some((date(&d[i])?, dur[i].filter(|v| *v > 0.0)?, hr[i].filter(|v| *v > 30.0)))).collect())
}

fn plan_text(rt: &Runtime, day: NaiveDate) -> Vec<String> {
    let Ok(Some(df)) = rt.store.read(&PLAN_ENTRIES) else { return vec![] };
    let key = day.to_string();
    col_str(&df, "date").iter().zip(col_str(&df, "text")).filter(|(d, t)| d.starts_with(&key) && !t.is_empty()).map(|(_, t)| t).collect()
}

/// Stav k danému dni: vše, co ukazuje stránka i karta na přehledu.
pub struct Status {
    pub acute: f64,
    pub chronic: f64,
    pub acwr: Option<f64>,
    pub hrv: (Option<f64>, Option<f64>),
    pub rhr: (Option<f64>, Option<f64>),
    pub sleep_h: (Option<f64>, Option<f64>),
    /// Subjektivní stav: průměr skóre check-inu 7 a 28 dní (#248).
    pub wellness: (Option<f64>, Option<f64>),
    pub wellness_days: BTreeMap<NaiveDate, f64>,
    /// Příznaky nemoci z dnešního check-inu, bez něj ze včerejšího.
    pub sick: bool,
    pub srpe: BTreeMap<NaiveDate, f64>,
    pub load: BTreeMap<NaiveDate, f64>,
    pub health: BTreeMap<&'static str, BTreeMap<NaiveDate, f64>>,
    pub rest: f64,
    /// Max. tep platný dnes a jeho původ.
    pub max: (f64, String),
}

pub fn status(rt: &Runtime, today: NaiveDate) -> Result<Status> {
    let h = health(rt)?;
    let acts = activities(rt)?;
    let rhr = h.get("rhr").cloned().unwrap_or_default();
    let rest = avg(&rhr, today, 28).unwrap_or(55.0);
    let tl = Timeline::load(rt);
    let load = daily_load(&acts, rest, |d| tl.max_hr(&d.to_string()).0);
    let max = tl.max_hr(&today.to_string());
    let (wellness_days, sick_days) = wellness(rt)?;
    let pair = |k: &str, scale: f64| {
        let s = h.get(k).cloned().unwrap_or_default();
        (avg(&s, today, 7).map(|v| v * scale), avg(&s, today, 28).map(|v| v * scale))
    };
    Ok(Status {
        acute: avg_load(&load, today, 7),
        chronic: avg_load(&load, today, 28),
        acwr: acwr(&load, today),
        hrv: pair("hrv_avg", 1.0),
        rhr: pair("rhr", 1.0),
        sleep_h: pair("sleep_s", 1.0 / 3600.0),
        wellness: (avg(&wellness_days, today, 7).map(f64::round), avg(&wellness_days, today, 28).map(f64::round)),
        sick: is_sick(&sick_days, today),
        wellness_days,
        srpe: session_rpe(rt)?,
        load,
        health: h,
        rest,
        max,
    })
}

/// Krátké doporučení z regenerace: HRV pod základem o víc než 10 % nebo klidový tep o 3+ tepy výš.
pub fn advice(s: &Status) -> Option<&'static str> {
    let hrv_low = matches!(s.hrv, (Some(a), Some(b)) if b > 0.0 && a < b * 0.9);
    let rhr_up = matches!(s.rhr, (Some(a), Some(b)) if a >= b + 3.0);
    let overload = s.acwr.is_some_and(|v| v > 1.5);
    if s.sick {
        return Some(peaka_core::tr!("Hlásíš příznaky nemoci: dnes raději volno nebo jen lehký pohyb."));
    }
    // subjektivní stav o 10 bodů pod základem počítá jako zaostávající regenerace
    let feel_low = matches!(s.wellness, (Some(a), Some(b)) if a <= b - 10.0);
    match (hrv_low || rhr_up || feel_low, overload) {
        (true, true) => Some(peaka_core::tr!("Regenerace zaostává a zátěž roste rychle: zvaž lehčí den nebo volno a domluv se s trenérkou.")),
        (true, false) => Some(peaka_core::tr!("Regenerace zaostává (HRV, klidový tep nebo tvůj pocit): dnešní trénink spíš lehčeji.")),
        (false, true) => Some(peaka_core::tr!("Zátěž roste rychle; regenerace zatím drží, hlídej spánek a lehké dny.")),
        _ => None,
    }
}

#[derive(Serialize)]
pub struct Metric {
    pub key: &'static str,
    pub label: &'static str,
    pub unit: &'static str,
    pub week: Option<f64>,
    pub base: Option<f64>,
    pub higher_better: bool,
}

#[derive(Serialize)]
pub struct DayData {
    pub date: String,
    pub load: f64,
    pub acwr: Option<f64>,
    pub hrv: Option<f64>,
    pub rhr: Option<f64>,
    pub body_battery: Option<f64>,
    pub sleep_h: Option<f64>,
    /// Skóre ranního check-inu (0–100).
    pub wellness: Option<f64>,
    /// Session RPE (RPE × minuty).
    pub srpe: Option<f64>,
    /// Z Garminu (#247): průměrný stres, kroky, intenzivní minuty (střední + 2× vysoká), dech a SpO2 v noci.
    pub stress: Option<f64>,
    pub steps: Option<f64>,
    pub intensity_min: Option<f64>,
    pub resp: Option<f64>,
    pub spo2: Option<f64>,
}

/// Fáze spánku: průměr za 7 dní v hodinách.
#[derive(Serialize)]
pub struct SleepStages {
    pub deep: f64,
    pub rem: f64,
    pub light: f64,
    pub awake: f64,
    pub nights: usize,
}

/// Zátěž podle Garminu (#247): akutní a chronická, měsíční zátěž podle zaměření s cílovými pásmy a stav tréninku.
#[derive(Serialize)]
pub struct GarminLoad {
    pub date: String,
    pub acute: Option<f64>,
    pub chronic: Option<f64>,
    pub aer_low: Option<f64>,
    pub aer_high: Option<f64>,
    pub anaer: Option<f64>,
    pub vo2max: Option<f64>,
    /// Souhrn training statusu (fráze a cílová pásma), jak ho uložil modul mostu.
    pub status: Option<serde_json::Value>,
}

/// Data stránky pro webovou aplikaci (`GET /m/readiness/data`).
#[derive(Serialize)]
pub struct Data {
    pub acwr: Option<f64>,
    pub acwr_label: Option<&'static str>,
    /// `ok`, `warn`, `bad`, `muted`.
    pub tone: &'static str,
    pub acute: f64,
    pub chronic: f64,
    pub advice: Option<&'static str>,
    pub plan_today: Vec<String>,
    pub plan_tomorrow: Vec<String>,
    pub metrics: Vec<Metric>,
    pub days: Vec<DayData>,
    pub rest_hr: f64,
    pub max_hr: f64,
    /// Odkud je max. tep (např. „laktátový test od 2026-10-01“).
    pub max_hr_source: String,
    pub sleep_stages: Option<SleepStages>,
    pub garmin: Option<GarminLoad>,
}

/// Poslední souhrn training statusu z profilu (klíč `garmin.training_status`).
fn training_status(rt: &Runtime) -> Option<serde_json::Value> {
    let df = rt.store.read(&peaka_core::schema::PROFILE).ok()??;
    let (k, vf, v) = (col_str(&df, "key"), col_str(&df, "valid_from"), col_str(&df, "value_json"));
    let i = (0..df.height()).filter(|i| k[*i] == "garmin.training_status").max_by(|a, b| vf[*a].cmp(&vf[*b]))?;
    serde_json::from_str(&v[i]).ok()
}

fn sleep_stages(s: &Status, today: NaiveDate) -> Option<SleepStages> {
    let g = |k: &str| s.health.get(k);
    let (deep, rem, light) = (g("sleep_deep_s")?, g("sleep_rem_s")?, g("sleep_light_s")?);
    let days: Vec<NaiveDate> = deep.range(today - Duration::days(6)..=today).map(|(d, _)| *d).filter(|d| rem.contains_key(d) && light.contains_key(d)).collect();
    if days.is_empty() {
        return None;
    }
    let h = |m: Option<&BTreeMap<NaiveDate, f64>>| {
        let m = m?;
        Some((days.iter().filter_map(|d| m.get(d)).sum::<f64>() / days.len() as f64 / 360.0).round() / 10.0)
    };
    Some(SleepStages { deep: h(Some(deep))?, rem: h(Some(rem))?, light: h(Some(light))?, awake: h(g("sleep_awake_s")).unwrap_or(0.0), nights: days.len() })
}

fn garmin_load(rt: &Runtime, s: &Status) -> Option<GarminLoad> {
    let last = |k: &str| s.health.get(k).and_then(|m| m.iter().next_back()).map(|(d, v)| (*d, *v));
    let (date, _) = ["load_acute", "load_aer_low", "vo2max"].iter().filter_map(|k| last(k)).max_by_key(|(d, _)| *d)?;
    let on = |k: &str| s.health.get(k).and_then(|m| m.get(&date).copied());
    Some(GarminLoad {
        date: date.to_string(),
        acute: on("load_acute"),
        chronic: on("load_chronic"),
        aer_low: on("load_aer_low"),
        aer_high: on("load_aer_high"),
        anaer: on("load_anaer"),
        vo2max: last("vo2max").map(|(_, v)| v),
        status: training_status(rt),
    })
}

pub fn data(rt: &Runtime, today: NaiveDate) -> Result<Data> {
    let s = status(rt, today)?;
    let tone = match s.acwr {
        None => "muted",
        Some(v) if v < 0.8 => "muted",
        Some(v) if v <= 1.3 => "ok",
        Some(v) if v <= 1.5 => "warn",
        Some(_) => "bad",
    };
    let m = |key, label, unit, (week, base): (Option<f64>, Option<f64>), higher_better| Metric { key, label, unit, week, base, higher_better };
    let series = |k: &str, d: &NaiveDate| s.health.get(k).and_then(|m| m.get(d).copied());
    let pair = |k: &str| {
        let m = s.health.get(k).cloned().unwrap_or_default();
        (avg(&m, today, 7).map(f64::round), avg(&m, today, 28).map(f64::round))
    };
    let days = (0..DAYS)
        .rev()
        .map(|i| today - Duration::days(i))
        .map(|d| DayData {
            date: d.to_string(),
            load: s.load.get(&d).copied().unwrap_or(0.0).round(),
            acwr: acwr(&s.load, d).map(|v| (v * 100.0).round() / 100.0),
            hrv: series("hrv_avg", &d),
            rhr: series("rhr", &d),
            body_battery: series("bb_max", &d),
            sleep_h: series("sleep_s", &d).map(|v| (v / 360.0).round() / 10.0),
            wellness: s.wellness_days.get(&d).copied(),
            srpe: s.srpe.get(&d).map(|v| v.round()),
            stress: series("stress_avg", &d),
            steps: series("steps", &d),
            intensity_min: match (series("im_moderate", &d), series("im_vigorous", &d)) {
                (None, None) => None,
                (m, v) => Some(m.unwrap_or(0.0) + 2.0 * v.unwrap_or(0.0)),
            },
            resp: series("resp_sleep", &d),
            spo2: series("spo2_sleep", &d),
        })
        .collect();
    Ok(Data {
        acwr: s.acwr,
        acwr_label: s.acwr.map(|v| acwr_label(v).0),
        tone,
        acute: s.acute,
        chronic: s.chronic,
        advice: advice(&s),
        plan_today: plan_text(rt, today),
        plan_tomorrow: plan_text(rt, today + Duration::days(1)),
        metrics: vec![
            m("hrv", peaka_core::tr!("HRV"), "ms", s.hrv, true),
            m("rhr", peaka_core::tr!("Klidový tep"), peaka_core::tr!("tepů/min"), s.rhr, false),
            m("sleep", peaka_core::tr!("Spánek"), "h", s.sleep_h, true),
            m("wellness", peaka_core::tr!("Subjektivní stav"), "/100", s.wellness, true),
            m("stress", peaka_core::tr!("Stres přes den"), "", pair("stress_avg"), false),
        ]
        .into_iter()
        .filter(|m| !matches!(m.key, "stress" | "wellness") || m.week.is_some())
        .collect(),
        days,
        rest_hr: s.rest,
        max_hr: s.max.0,
        max_hr_source: s.max.1.clone(),
        sleep_stages: sleep_stages(&s, today),
        garmin: garmin_load(rt, &s),
    })
}

async fn data_route(State(rt): State<Arc<Runtime>>) -> Response {
    match data(&rt, Local::now().date_naive()) {
        Ok(d) => Json(d).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")).into_response(),
    }
}

pub struct Readiness;

impl Module for Readiness {
    fn manifest(&self) -> &'static Manifest {
        &MANIFEST
    }

    fn router(&self, rt: Arc<Runtime>) -> Option<Router> {
        Some(Router::new().route("/data", get(data_route)).with_state(rt))
    }

    fn cards(&self, rt: &Runtime) -> Vec<Card> {
        let Ok(s) = status(rt, Local::now().date_naive()) else { return vec![] };
        let Some(v) = s.acwr else { return vec![] };
        let (txt, cls) = acwr_label(v);
        let tone = match cls {
            "ok" => "ok",
            "err" => "bad",
            _ => "",
        };
        vec![Card {
            module: "",
            title: peaka_core::tr!("Poměr zátěže 7/28 dní").into(),
            value: format!("{v:.2}"),
            unit: String::new(),
            note: advice(&s).map_or_else(|| txt.to_string(), |a| format!("{txt}. {a}")),
            tone,
            href: "/m/readiness".into(),
            permission: Some("readiness:read"),
        }]
    }

}

#[cfg(test)]
mod tests {
    use super::*;
    use polars::prelude::*;
    use peaka_core::store::Store;

    fn d(day: i64) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 3, 1).unwrap() + Duration::days(day)
    }

    #[test]
    fn trimp_z_tepu() {
        // hodina na 75 % HRR: 60 × 0,75 × 0,64 × e^1,44 ≈ 121,6
        let t = trimp(3600.0, Some(50.0 + 0.75 * 140.0), 50.0, 190.0);
        assert!((t - 121.6).abs() < 0.1, "{t}");
        assert!(trimp(3600.0, None, 50.0, 190.0) < t, "bez tepu jako lehká");
        assert_eq!(trimp(3600.0, Some(40.0), 50.0, 190.0), 0.0, "tep pod klidovým = 0");
    }

    #[test]
    fn pomer_zateze() {
        // 4 týdny po 50 denně, poslední týden 100 denně
        let mut load = BTreeMap::new();
        for i in 0..28 {
            load.insert(d(i), if i >= 21 { 100.0 } else { 50.0 });
        }
        assert_eq!(avg_load(&load, d(27), 7), 100.0);
        assert!((avg_load(&load, d(27), 28) - 62.5).abs() < 1e-9);
        assert!((acwr(&load, d(27)).unwrap() - 1.6).abs() < 1e-9);
        assert_eq!(acwr_label(1.6).0, "vysoká – riziko přetížení");
        assert_eq!(acwr(&BTreeMap::new(), d(27)), None);
    }

    #[test]
    fn doporuceni() {
        let mut s = Status {
            acute: 0.0,
            chronic: 0.0,
            acwr: Some(1.0),
            hrv: (Some(50.0), Some(60.0)),
            rhr: (Some(50.0), Some(50.0)),
            sleep_h: (None, None),
            wellness: (None, None),
            wellness_days: BTreeMap::new(),
            sick: false,
            srpe: BTreeMap::new(),
            load: BTreeMap::new(),
            health: BTreeMap::new(),
            rest: 50.0,
            max: (190.0, String::new()),
        };
        assert!(advice(&s).unwrap().starts_with("Regenerace zaostává (HRV"));
        s.hrv = (Some(58.0), Some(60.0));
        assert_eq!(advice(&s), None);
        s.acwr = Some(1.7);
        assert!(advice(&s).unwrap().starts_with("Zátěž roste"));
        s.acwr = Some(1.0);
        s.wellness = (Some(55.0), Some(70.0));
        assert!(advice(&s).unwrap().starts_with("Regenerace zaostává"), "pocit pod základem");
        s.sick = true;
        assert!(advice(&s).unwrap().starts_with("Hlásíš příznaky nemoci"));
    }

    #[test]
    fn session_rpe_z_aktivit_a_planu() {
        use peaka_core::{schema::DEFAULT_ATHLETE, store::Store};
        use polars::prelude::*;
        let dir = std::env::temp_dir().join(format!("peaka-srpe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let rt = Runtime::new(Store::open(&dir).unwrap(), vec![]).unwrap();
        let acts = df!("id" => ["x:1", "x:2", "x:3"], "athlete_id" => [DEFAULT_ATHLETE; 3], "source" => ["x"; 3],
            "external_id" => ["1", "2", "3"], "date" => ["2026-03-01", "2026-03-01", "2026-03-02"], "duration_s" => [3600.0, 1800.0, 600.0]).unwrap();
        rt.store.upsert(&ACTIVITIES, acts).unwrap();
        let feel = df!("athlete_id" => [DEFAULT_ATHLETE], "activity_id" => ["x:1"], "rpe" => [6.0], "feeling" => [""]).unwrap();
        rt.store.upsert(&ACTIVITY_FEEL, feel).unwrap();
        let plan = df!("id" => ["p:1"], "athlete_id" => [DEFAULT_ATHLETE], "source" => ["p"], "date" => ["2026-03-01"],
            "rpe" => [4.0], "activity_id" => ["x:2"]).unwrap();
        rt.store.upsert(&PLAN_ENTRIES, plan).unwrap();
        let s = session_rpe(&rt).unwrap();
        let d = |x| NaiveDate::parse_from_str(x, "%Y-%m-%d").unwrap();
        assert_eq!(s.get(&d("2026-03-01")), Some(&(360.0 + 120.0)), "60 min × 6 + 30 min × 4 z plánu");
        assert_eq!(s.get(&d("2026-03-02")), None, "bez RPE se nepočítá");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn stav_z_tabulek() {
        let dir = std::env::temp_dir().join(format!("peaka-readiness-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let rt = Runtime::with_env(Store::open(&dir).unwrap(), vec![Arc::new(Readiness)], Box::new(|_| None)).unwrap();
        let today = d(40);
        let dates: Vec<String> = (0..30).map(|i| (today - Duration::days(i)).to_string()).collect();
        let n = dates.len();
        rt.store
            .upsert(
                &HEALTH_DAILY,
                df!("athlete_id" => vec![1i64; n], "source" => vec!["garmin-bridge"; n], "date" => dates.clone(),
                    "hrv_avg" => (0..n).map(|i| if i < 7 { 40.0 } else { 60.0 }).collect::<Vec<f64>>(),
                    "rhr" => vec![50.0; n], "sleep_s" => vec![7.5 * 3600.0; n])
                .unwrap(),
            )
            .unwrap();
        rt.store
            .upsert(
                &ACTIVITIES,
                df!("id" => (0..n).map(|i| format!("a{i}")).collect::<Vec<_>>(), "athlete_id" => vec![1i64; n],
                    "source" => vec!["manual"; n], "date" => dates, "type" => vec!["running"; n],
                    "duration_s" => vec![3600.0; n], "avg_hr" => vec![Some(150.0); n], "max_hr" => vec![Some(185.0); n])
                .unwrap(),
            )
            .unwrap();
        let s = status(&rt, today).unwrap();
        let d = data(&rt, today).unwrap();
        let _ = std::fs::remove_dir_all(dir);
        assert_eq!((d.tone, d.days.len()), ("ok", DAYS as usize));
        assert_eq!(d.days.last().unwrap().date, today.to_string());
        assert_eq!(d.metrics[0].week, Some(40.0));
        assert_eq!(s.rest, 50.0);
        assert_eq!(s.max, (185.0, "nejvyšší naměřený".to_string()), "bez testu a profilu");
        assert!((s.acwr.unwrap() - 1.0).abs() < 1e-9, "stejná zátěž každý den");
        assert_eq!(s.hrv.0, Some(40.0));
        assert!(s.hrv.1.unwrap() < 60.0 && s.hrv.1.unwrap() > 40.0);
        assert_eq!(s.sleep_h.0, Some(7.5));
        assert!(advice(&s).unwrap().starts_with("Regenerace zaostává (HRV"));
    }

    #[test]
    fn max_tep_z_testu_podle_dne() {
        let dir = std::env::temp_dir().join(format!("peaka-readiness-lt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let rt = Runtime::with_env(Store::open(&dir).unwrap(), vec![Arc::new(Readiness)], Box::new(|_| None)).unwrap();
        let dates: Vec<String> = (0..10).map(|i| d(i).to_string()).collect();
        let n = dates.len();
        rt.store
            .upsert(
                &ACTIVITIES,
                df!("id" => (0..n).map(|i| format!("a{i}")).collect::<Vec<_>>(), "athlete_id" => vec![1i64; n],
                    "source" => vec!["manual"; n], "date" => dates, "type" => vec!["running"; n],
                    "duration_s" => vec![3600.0; n], "avg_hr" => vec![Some(150.0); n], "max_hr" => vec![Some(180.0); n])
                .unwrap(),
            )
            .unwrap();
        let z = peaka_core::zones::ZoneSet { from: [110.0, 130.0, 145.0, 160.0, 170.0], max: Some(195.0), ..Default::default() };
        peaka_core::zones::save(&rt, &d(5).to_string(), &z).unwrap();
        let s = status(&rt, d(9)).unwrap();
        let _ = std::fs::remove_dir_all(dir);
        assert_eq!(s.max, (195.0, format!("laktátový test od {}", d(5))));
        assert!(s.load[&d(6)] < s.load[&d(4)], "po testu vyšší max. tep → stejný tep je menší zátěž");
        assert_eq!(s.load[&d(4)], s.load[&d(0)], "před testem naměřené maximum");
    }

    #[test]
    fn nemoc_rozhoduje_dnesni_check_in() {
        let d = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap();
        let today = d("2030-01-10");
        let m = |v: &[(&str, bool)]| v.iter().map(|(k, s)| (d(k), *s)).collect::<BTreeMap<_, _>>();
        assert!(is_sick(&m(&[("2030-01-09", true)]), today), "včera nemoc, dnes check-in chybí");
        assert!(!is_sick(&m(&[("2030-01-09", true), ("2030-01-10", false)]), today), "dnes už zdravý");
        assert!(is_sick(&m(&[("2030-01-10", true)]), today));
        assert!(!is_sick(&m(&[("2030-01-08", true)]), today), "předevčírem se nepočítá");
        assert!(!is_sick(&m(&[]), today));
    }
}
