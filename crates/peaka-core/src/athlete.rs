//! Profil sportovce (#244): pohlaví, datum narození, výška, váha, tep a prahy.
//!
//! Hodnoty leží v tabulce `profile` pod klíči `athlete.<pole>` (JSON), každá se zdrojem a dnem, od kterého
//! platí. Garmin (modul mostu) zapisuje jen změny, takže vzniká historie. Ruční hodnota (zdroj `manual`)
//! má přednost; když ji sportovec smaže, platí zase Garmin. Max. a klidový tep se bez zadání doplní
//! z nastavení zón Garminu a z denního zdraví. Hodnoty jsou osobní: nelogují se ani nejdou do auditu.
use crate::{
    audit::audit,
    runtime::Runtime,
    schema::{DEFAULT_ATHLETE, HEALTH_DAILY, PROFILE, SOURCE_MANUAL},
    web::{col_f64, col_str},
};
use anyhow::{bail, Result};
use axum::{
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Json, Response},
    routing::get,
    Router,
};
use chrono::{Datelike, Local, NaiveDate};
use polars::prelude::*;
use serde::Serialize;
use serde_json::{json, Value};
use std::{collections::BTreeMap, sync::Arc};

/// Předpona klíčů profilu sportovce v tabulce `profile`.
pub const PREFIX: &str = "athlete.";

/// Pole profilu: klíč, rozsah pro číselná pole (min, max).
pub const FIELDS: &[(&str, Option<(f64, f64)>)] = &[
    ("gender", None),
    ("birth_date", None),
    ("height_cm", Some((100.0, 250.0))),
    ("weight_kg", Some((25.0, 250.0))),
    ("max_hr", Some((120.0, 240.0))),
    ("resting_hr", Some((25.0, 110.0))),
    ("lt_hr", Some((90.0, 230.0))),
    // tempo na laktátovém prahu, sekundy na km
    ("lt_pace_s", Some((150.0, 600.0))),
    ("vo2max", Some((15.0, 95.0))),
];

/// Hodnota pole a odkud je.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FieldValue {
    pub value: Value,
    /// `manual`, `garmin-bridge`, `zones` (nastavení zón Garminu), `health` (průměr klidového tepu)
    pub source: String,
    /// Den, od kterého hodnota platí (u odvozených hodnot den výpočtu).
    pub since: String,
}

/// Vyřešený profil: pro každé pole nejnovější ruční hodnota, jinak nejnovější z jiného zdroje.
#[derive(Debug, Default, Serialize)]
pub struct Profile {
    pub fields: BTreeMap<String, FieldValue>,
    /// Věk v celých letech k dnešku (z data narození).
    pub age: Option<i32>,
    /// Hodnoty z Garminu, i když je ruční přebíjí (aby šlo vidět, co ruční hodnota nahradila).
    pub garmin: BTreeMap<String, Value>,
}

impl Profile {
    pub fn num(&self, field: &str) -> Option<f64> {
        self.fields.get(field)?.value.as_f64()
    }
    pub fn text(&self, field: &str) -> Option<&str> {
        self.fields.get(field)?.value.as_str()
    }
}

/// Všechny uložené hodnoty profilu: (pole, zdroj, platí od, hodnota).
fn rows(rt: &Runtime) -> Result<Vec<(String, String, String, Value)>> {
    let Some(df) = rt.store.read(&PROFILE)? else { return Ok(vec![]) };
    let (key, src, vf, v) = (col_str(&df, "key"), col_str(&df, "source"), col_str(&df, "valid_from"), col_str(&df, "value_json"));
    Ok((0..df.height())
        .filter_map(|i| {
            let field = key[i].strip_prefix(PREFIX)?;
            let value: Value = serde_json::from_str(&v[i]).ok()?;
            (!value.is_null()).then(|| (field.to_string(), src[i].clone(), vf[i].clone(), value))
        })
        .collect())
}

/// Věk k danému dni.
pub fn age(birth: &str, today: NaiveDate) -> Option<i32> {
    let b = NaiveDate::parse_from_str(birth, "%Y-%m-%d").ok()?;
    let mut a = today.year() - b.year();
    if (today.month(), today.day()) < (b.month(), b.day()) {
        a -= 1;
    }
    (0..130).contains(&a).then_some(a)
}

pub fn resolve(rt: &Runtime) -> Result<Profile> {
    resolve_at(rt, Local::now().date_naive())
}

pub fn resolve_at(rt: &Runtime, today: NaiveDate) -> Result<Profile> {
    let mut rows = rows(rt)?;
    rows.sort_by(|a, b| a.2.cmp(&b.2));
    let mut p = Profile::default();
    let mut manual = BTreeMap::new();
    for (field, src, vf, value) in rows {
        let fv = FieldValue { value: value.clone(), source: src.clone(), since: vf };
        if src == SOURCE_MANUAL {
            manual.insert(field, fv);
        } else {
            p.garmin.insert(field.clone(), value);
            p.fields.insert(field, fv);
        }
    }
    p.fields.extend(manual);
    // bez zadání: max. tep z nastavení zón Garminu, klidový tep jako průměr posledních 14 dní zdraví
    if !p.fields.contains_key("max_hr") {
        if let Some((vf, m)) = crate::zones::list_garmin(rt)?.into_iter().find_map(|(vf, z)| Some((vf, z.max?))) {
            p.fields.insert("max_hr".into(), FieldValue { value: json!(m), source: "zones".into(), since: vf });
        }
    }
    if !p.fields.contains_key("resting_hr") {
        if let Some(r) = recent_rhr(rt, today)? {
            p.fields.insert("resting_hr".into(), FieldValue { value: json!(r), source: "health".into(), since: today.to_string() });
        }
    }
    // váha: novější vážení (#245) má přednost před hodnotou z profilu Garminu; ruční zadání vyhrává vždy
    if p.fields.get("weight_kg").is_none_or(|f| f.source != SOURCE_MANUAL) {
        if let Some(w) = crate::weight::latest(rt)?.filter(|w| p.fields.get("weight_kg").is_none_or(|f| w.date >= f.since)) {
            p.fields.insert("weight_kg".into(), FieldValue { value: json!(w.kg), source: "weight".into(), since: w.date });
        }
    }
    p.age = p.text("birth_date").and_then(|b| age(b, today));
    Ok(p)
}

/// Průměrný klidový tep za posledních 14 dní (zaokrouhlený), když jsou aspoň 3 dny.
fn recent_rhr(rt: &Runtime, today: NaiveDate) -> Result<Option<f64>> {
    let Some(df) = rt.store.read(&HEALTH_DAILY)? else { return Ok(None) };
    let from = (today - chrono::Duration::days(14)).to_string();
    let (date, rhr) = (col_str(&df, "date"), col_f64(&df, "rhr"));
    let vals: Vec<f64> = (0..df.height()).filter(|i| date[*i] >= from && date[*i] <= today.to_string()).filter_map(|i| rhr[i]).filter(|v| *v > 0.0).collect();
    Ok((vals.len() >= 3).then(|| (vals.iter().sum::<f64>() / vals.len() as f64).round()))
}

/// Zkontroluje a znormalizuje hodnotu pole (`null` = smazat).
pub fn check(field: &str, v: &Value) -> Result<Value> {
    let Some((_, range)) = FIELDS.iter().find(|(k, _)| *k == field) else { bail!(crate::tr!("neznámé pole profilu")) };
    if v.is_null() || v.as_str().is_some_and(|s| s.trim().is_empty()) {
        return Ok(Value::Null);
    }
    match (field, range) {
        ("gender", _) => match v.as_str().map(str::trim) {
            Some(g @ ("male" | "female")) => Ok(json!(g)),
            _ => bail!(crate::tr!("pohlaví musí být muž nebo žena")),
        },
        ("birth_date", _) => {
            let s = v.as_str().unwrap_or("").trim();
            match NaiveDate::parse_from_str(s, "%Y-%m-%d") {
                Ok(d) if age(s, Local::now().date_naive()).is_some_and(|a| (5..=110).contains(&a)) => Ok(json!(d.to_string())),
                _ => bail!(crate::tr!("datum narození musí být ve tvaru RRRR-MM-DD")),
            }
        }
        (_, Some((lo, hi))) => {
            let n = v.as_f64().or_else(|| v.as_str()?.trim().replace(',', ".").parse().ok());
            match n {
                Some(n) if (*lo..=*hi).contains(&n) => Ok(json!((n * 10.0).round() / 10.0)),
                _ => bail!(crate::trf!("hodnota mimo rozsah {lo}–{hi}")),
            }
        }
        _ => bail!(crate::tr!("neznámé pole profilu")),
    }
}

/// Zapíše hodnoty z jiného zdroje než ručně (např. Garmin), jen ty, které se od posledních liší.
/// Vrací počet nových záznamů.
pub fn save_source(rt: &Runtime, source: &str, day: &str, values: &[(&str, Value)]) -> Result<usize> {
    let mut latest: BTreeMap<String, (String, Value)> = BTreeMap::new();
    for (f, s, vf, v) in rows(rt)? {
        if s == source && latest.get(&f).is_none_or(|(d, _)| *d <= vf) {
            latest.insert(f, (vf, v));
        }
    }
    let changed: Vec<(String, String)> = values
        .iter()
        .filter_map(|(f, v)| {
            let v = check(f, v).ok().filter(|v| !v.is_null())?;
            (latest.get(*f).map(|(_, old)| old) != Some(&v)).then(|| (format!("{PREFIX}{f}"), v.to_string()))
        })
        .collect();
    if changed.is_empty() {
        return Ok(0);
    }
    let n = changed.len();
    let df = df!(
        "athlete_id" => vec![DEFAULT_ATHLETE; n], "source" => vec![source; n],
        "key" => changed.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), "valid_from" => vec![day; n],
        "value_json" => changed.iter().map(|(_, v)| v.as_str()).collect::<Vec<_>>()
    )?;
    rt.store.upsert(&PROFILE, df)?;
    Ok(n)
}

/// Ruční hodnoty: číslo nebo text nastaví (platí od dneška), `null` ruční hodnotu smaže (platí zase Garmin).
pub fn save_manual(rt: &Runtime, values: &serde_json::Map<String, Value>, today: NaiveDate) -> Result<Vec<String>> {
    let mut set = vec![];
    let mut clear = vec![];
    for (f, v) in values {
        let v = check(f, v)?;
        if v.is_null() { clear.push(f.clone()) } else { set.push((format!("{PREFIX}{f}"), v.to_string())) }
    }
    if !clear.is_empty() {
        let keys: Vec<String> = clear.iter().map(|f| format!("{PREFIX}{f}")).collect();
        let old = col("source").eq(lit(SOURCE_MANUAL)).and(any_key(&keys));
        rt.store.replace(&PROFILE, old, DataFrame::empty_with_schema(&Schema::default()))?;
    }
    if !set.is_empty() {
        // jedna ruční hodnota na pole: starší ruční záznamy se nahradí
        let keys: Vec<String> = set.iter().map(|(k, _)| k.clone()).collect();
        let n = set.len();
        let df = df!(
            "athlete_id" => vec![DEFAULT_ATHLETE; n], "source" => vec![SOURCE_MANUAL; n],
            "key" => keys.clone(), "valid_from" => vec![today.to_string(); n],
            "value_json" => set.iter().map(|(_, v)| v.as_str()).collect::<Vec<_>>()
        )?;
        let old = col("source").eq(lit(SOURCE_MANUAL)).and(any_key(&keys));
        rt.store.replace(&PROFILE, old, df)?;
    }
    Ok(values.keys().cloned().collect())
}

/// `key` je jeden z daných klíčů.
fn any_key(keys: &[String]) -> Expr {
    keys.iter().fold(lit(false), |e, k| e.or(col("key").eq(lit(k.clone()))))
}

// ---------- API ----------

async fn get_profile(State(rt): State<Arc<Runtime>>) -> Response {
    match resolve(&rt) {
        Ok(p) => Json(p).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")).into_response(),
    }
}

async fn put_profile(State(rt): State<Arc<Runtime>>, Json(v): Json<Value>) -> Response {
    let Some(map) = v.as_object() else {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": crate::tr!("chybí hodnoty profilu") }))).into_response();
    };
    match save_manual(&rt, map, Local::now().date_naive()) {
        Ok(fields) => {
            // do auditu jen názvy polí, nikdy hodnoty
            audit("profile-update", &fields.join(","));
            match resolve(&rt) {
                Ok(p) => Json(p).into_response(),
                Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")).into_response(),
            }
        }
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e.to_string() }))).into_response(),
    }
}

pub fn router(rt: Arc<Runtime>) -> Router {
    Router::new().route("/api/v1/ucet/profil", get(get_profile).put(put_profile)).with_state(rt)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    fn rt(name: &str) -> (Arc<Runtime>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("peaka-athlete-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        (Runtime::new(Store::open(&dir).unwrap(), vec![]).unwrap(), dir)
    }

    #[test]
    fn vek() {
        let d = |s| NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap();
        assert_eq!(age("1990-06-15", d("2026-06-14")), Some(35));
        assert_eq!(age("1990-06-15", d("2026-06-15")), Some(36));
        assert_eq!(age("nevim", d("2026-06-15")), None);
    }

    #[test]
    fn kontrola_hodnot() {
        assert_eq!(check("height_cm", &json!("181,5")).unwrap(), json!(181.5));
        assert!(check("height_cm", &json!(20)).is_err());
        assert_eq!(check("gender", &json!("female")).unwrap(), json!("female"));
        assert!(check("gender", &json!("x")).is_err());
        assert!(check("birth_date", &json!("1.1.1990")).is_err());
        assert_eq!(check("max_hr", &Value::Null).unwrap(), Value::Null);
        assert!(check("heslo", &json!(1)).is_err());
    }

    #[test]
    fn garmin_a_rucni_hodnoty() {
        let (rt, dir) = rt("profil");
        let today = NaiveDate::from_ymd_opt(2026, 6, 1).unwrap();
        let g = [("height_cm", json!(180)), ("weight_kg", json!(74.5)), ("birth_date", json!("1985-04-12")), ("lt_hr", json!(999))];
        // neplatná hodnota z Garminu (lt_hr) se přeskočí
        assert_eq!(save_source(&rt, "garmin-bridge", "2026-05-01", &g).unwrap(), 3);
        assert_eq!(save_source(&rt, "garmin-bridge", "2026-05-02", &g).unwrap(), 0, "beze změny nic nového");
        assert_eq!(save_source(&rt, "garmin-bridge", "2026-05-20", &[("weight_kg", json!(73.0))]).unwrap(), 1);
        let p = resolve_at(&rt, today).unwrap();
        assert_eq!((p.num("weight_kg"), p.age), (Some(73.0), Some(41)));
        assert_eq!(p.fields["weight_kg"].since, "2026-05-20");

        let m = json!({"weight_kg": "72", "max_hr": 190});
        save_manual(&rt, m.as_object().unwrap(), today).unwrap();
        let p = resolve_at(&rt, today).unwrap();
        assert_eq!((p.num("weight_kg"), p.fields["weight_kg"].source.as_str()), (Some(72.0), SOURCE_MANUAL));
        assert_eq!(p.garmin["weight_kg"], json!(73.0), "hodnota z Garminu zůstává vidět");
        assert_eq!(p.num("max_hr"), Some(190.0));
        // smazání ruční hodnoty vrátí Garmin
        save_manual(&rt, json!({"weight_kg": null}).as_object().unwrap(), today).unwrap();
        let p = resolve_at(&rt, today).unwrap();
        assert_eq!((p.num("weight_kg"), p.fields["weight_kg"].source.as_str()), (Some(73.0), "garmin-bridge"));
        assert!(save_manual(&rt, json!({"height_cm": 5}).as_object().unwrap(), today).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
