//! Subjektivní stav (#248): ranní check-in a pocit z aktivity.
//!
//! Ranní check-in je pět údajů na stupnici 1–5, kde 5 je vždy nejlepší: energie (opak únavy), svaly
//! (opak bolesti), nálada, spánek a stres. K tomu příznaky nemoci a poznámka. Skóre 0–100 je průměr
//! stupnic (vzor: Hooperův index a wellness dotazníky ve sportu; jedna směrovost, aby se
//! nepletlo, co je dobře). Po aktivitě RPE 1–10 (Borg CR-10) a pocit; zátěž session RPE = RPE × minuty.
//! Údaje jsou osobní: nelogují se a do auditu jde jen den nebo id aktivity.
use crate::{
    audit::audit,
    runtime::Runtime,
    schema::{ACTIVITY_FEEL, DEFAULT_ATHLETE, SOURCE_MANUAL, WELLNESS},
    web::{col_f64, col_str},
};
use anyhow::{bail, Result};
use axum::{
    extract::{Path as UrlPath, Query, State},
    http::StatusCode,
    response::{IntoResponse, Json, Response},
    routing::{get, put},
    Router,
};
use chrono::{Duration, Local, NaiveDate};
use polars::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeMap, sync::Arc};

/// Stupnice ranního check-inu (1–5, 5 = nejlepší).
pub const SCALES: &[&str] = &["energy", "muscles", "mood", "sleep", "stress"];

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CheckIn {
    pub date: String,
    /// Hodnoty stupnic, které sportovec vyplnil.
    pub scales: BTreeMap<String, f64>,
    pub sick: bool,
    pub note: String,
    /// 0–100 z vyplněných stupnic.
    pub score: Option<f64>,
}

/// Skóre 0–100: průměr stupnic převedený z 1–5.
pub fn score(scales: &BTreeMap<String, f64>) -> Option<f64> {
    let v: Vec<f64> = SCALES.iter().filter_map(|k| scales.get(*k).copied()).collect();
    (!v.is_empty()).then(|| ((v.iter().sum::<f64>() / v.len() as f64 - 1.0) * 25.0).round())
}

pub fn load(rt: &Runtime) -> Result<Vec<CheckIn>> {
    let Some(df) = rt.store.read(&WELLNESS)? else { return Ok(vec![]) };
    let (date, note) = (col_str(&df, "date"), col_str(&df, "note"));
    let sick = col_f64(&df, "sick");
    let cols: Vec<(&str, Vec<Option<f64>>)> = SCALES.iter().map(|k| (*k, col_f64(&df, k))).collect();
    let mut out: Vec<CheckIn> = (0..df.height())
        .map(|i| {
            let scales: BTreeMap<String, f64> = cols.iter().filter_map(|(k, v)| v[i].map(|x| (k.to_string(), x))).collect();
            CheckIn { date: date[i].clone(), score: score(&scales), scales, sick: sick[i].unwrap_or(0.0) > 0.0, note: note[i].clone() }
        })
        .collect();
    out.sort_by(|a, b| b.date.cmp(&a.date));
    Ok(out)
}

/// Řádek check-inu z JSON `{energy, muscles, mood, sleep, stress, sick, note}`; aspoň jedna stupnice.
pub fn checkin_row(date: &str, v: &Value) -> Result<DataFrame> {
    let Ok(d) = NaiveDate::parse_from_str(date, "%Y-%m-%d") else { bail!(crate::tr!("datum ve tvaru RRRR-MM-DD")) };
    if d > Local::now().date_naive() + Duration::days(1) {
        bail!(crate::tr!("check-in nejde zapsat do budoucna"));
    }
    let note = v.get("note").and_then(Value::as_str).unwrap_or("").trim();
    if note.chars().count() > 1000 {
        bail!(crate::tr!("poznámka je delší než 1000 znaků"));
    }
    let mut cols = vec![
        Column::new("athlete_id".into(), [DEFAULT_ATHLETE]),
        Column::new("source".into(), [SOURCE_MANUAL]),
        Column::new("date".into(), [d.to_string()]),
    ];
    let mut any = false;
    for k in SCALES {
        let x = match v.get(*k) {
            None | Some(Value::Null) => None,
            Some(n) => match n.as_f64().or_else(|| n.as_str()?.trim().parse().ok()) {
                Some(x) if (1.0..=5.0).contains(&x) && x.fract() == 0.0 => Some(x),
                _ => bail!(crate::tr!("stupnice musí být celé číslo 1–5")),
            },
        };
        any |= x.is_some();
        cols.push(Column::new((*k).into(), [x]));
    }
    let sick = v.get("sick").and_then(Value::as_bool).unwrap_or(false);
    if !any && !sick && note.is_empty() {
        bail!(crate::tr!("vyplň aspoň jednu stupnici"));
    }
    cols.push(Column::new("sick".into(), [sick as i64]));
    cols.push(Column::new("note".into(), [note]));
    Ok(DataFrame::new(cols)?)
}

/// Pocit z aktivity.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Feel {
    pub rpe: Option<f64>,
    pub feeling: String,
    /// `activity` = zapsáno u aktivity, `plan` = převzato z položky plánu.
    pub source: String,
}

/// Pocity zapsané u aktivit: id aktivity → (RPE, pocit).
pub fn feels(rt: &Runtime) -> Result<BTreeMap<String, (Option<f64>, String)>> {
    let Some(df) = rt.store.read(&ACTIVITY_FEEL)? else { return Ok(BTreeMap::new()) };
    let (id, rpe, fe) = (col_str(&df, "activity_id"), col_f64(&df, "rpe"), col_str(&df, "feeling"));
    Ok((0..df.height()).map(|i| (id[i].clone(), (rpe[i], fe[i].clone()))).collect())
}

/// Řádek pocitu z aktivity `{rpe, feeling}`; obojí prázdné = smazat (`None`).
pub fn feel_row(activity_id: &str, v: &Value) -> Result<Option<DataFrame>> {
    let rpe = match v.get("rpe") {
        None | Some(Value::Null) => None,
        Some(n) => match n.as_f64().or_else(|| n.as_str().filter(|s| !s.trim().is_empty())?.trim().replace(',', ".").parse().ok()) {
            Some(x) if (1.0..=10.0).contains(&x) => Some(x),
            None if n.as_str().is_some_and(|s| s.trim().is_empty()) => None,
            _ => bail!(crate::tr!("RPE musí být 1–10")),
        },
    };
    let feeling = v.get("feeling").and_then(Value::as_str).unwrap_or("").trim();
    if feeling.chars().count() > 2000 {
        bail!(crate::tr!("pocit je delší než 2000 znaků"));
    }
    if rpe.is_none() && feeling.is_empty() {
        return Ok(None);
    }
    Ok(Some(df!(
        "athlete_id" => [DEFAULT_ATHLETE], "activity_id" => [activity_id], "rpe" => [rpe], "feeling" => [feeling]
    )?))
}

/// Pocit z aktivity: zapsaný u aktivity, jinak z položky plánu, ke které aktivita patří (sjednocení s RPE u plánu).
pub fn feel_of(rt: &Runtime, activity_id: &str, plan_id: Option<&str>) -> Result<Option<Feel>> {
    if let Some((rpe, feeling)) = feels(rt)?.remove(activity_id) {
        return Ok(Some(Feel { rpe, feeling, source: "activity".into() }));
    }
    let Some(pid) = plan_id else { return Ok(None) };
    let Some(df) = rt.store.read(&crate::schema::PLAN_ENTRIES)? else { return Ok(None) };
    let (id, rpe, fe) = (col_str(&df, "id"), col_f64(&df, "rpe"), col_str(&df, "feeling"));
    Ok((0..df.height())
        .find(|i| id[*i] == pid && (rpe[*i].is_some() || !fe[*i].is_empty()))
        .map(|i| Feel { rpe: rpe[i], feeling: fe[i].clone(), source: "plan".into() }))
}

// ---------- API ----------

#[derive(Deserialize)]
struct Range {
    days: Option<i64>,
}

#[derive(Serialize)]
struct Overview {
    items: Vec<CheckIn>,
    today: Option<CheckIn>,
    /// Průměrné skóre za 7 a 28 dní.
    week: Option<f64>,
    base: Option<f64>,
    scales: &'static [&'static str],
}

fn avg_score(items: &[CheckIn], today: NaiveDate, days: i64) -> Option<f64> {
    let from = (today - Duration::days(days - 1)).to_string();
    let v: Vec<f64> = items.iter().filter(|c| c.date >= from && c.date <= today.to_string()).filter_map(|c| c.score).collect();
    (!v.is_empty()).then(|| (v.iter().sum::<f64>() / v.len() as f64).round())
}

async fn overview(State(rt): State<Arc<Runtime>>, Query(q): Query<Range>) -> Response {
    let today = Local::now().date_naive();
    match load(&rt) {
        Ok(all) => {
            let from = (today - Duration::days(q.days.unwrap_or(30).clamp(1, 3660) - 1)).to_string();
            Json(Overview {
                today: all.iter().find(|c| c.date == today.to_string()).cloned(),
                week: avg_score(&all, today, 7),
                base: avg_score(&all, today, 28),
                items: all.into_iter().filter(|c| c.date >= from).collect(),
                scales: SCALES,
            })
            .into_response()
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")).into_response(),
    }
}

fn bad(e: anyhow::Error) -> Response {
    (StatusCode::BAD_REQUEST, Json(json!({ "error": e.to_string() }))).into_response()
}

async fn put_checkin(State(rt): State<Arc<Runtime>>, UrlPath(date): UrlPath<String>, Json(v): Json<Value>) -> Response {
    match checkin_row(&date, &v).and_then(|row| rt.store.upsert(&WELLNESS, row)) {
        Ok(_) => {
            audit("wellness-checkin", &date);
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => bad(e),
    }
}

async fn delete_checkin(State(rt): State<Arc<Runtime>>, UrlPath(date): UrlPath<String>) -> Response {
    let old = col("source").eq(lit(SOURCE_MANUAL)).and(col("date").eq(lit(date.clone())));
    match rt.store.replace(&WELLNESS, old, DataFrame::empty_with_schema(&Schema::default())) {
        Ok(_) => {
            audit("wellness-delete", &date);
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")).into_response(),
    }
}

async fn put_feel(State(rt): State<Arc<Runtime>>, UrlPath(id): UrlPath<String>, Json(v): Json<Value>) -> Response {
    let exists = rt.store.read(&crate::schema::ACTIVITIES).map(|df| df.is_some_and(|df| col_str(&df, "id").contains(&id)));
    if !matches!(exists, Ok(true)) {
        return (StatusCode::NOT_FOUND, crate::tr!("aktivita neexistuje")).into_response();
    }
    let old = col("activity_id").eq(lit(id.clone()));
    let res = feel_row(&id, &v).and_then(|row| match row {
        Some(row) => rt.store.replace(&ACTIVITY_FEEL, old, row).map(|_| ()),
        None => rt.store.replace(&ACTIVITY_FEEL, old, DataFrame::empty_with_schema(&Schema::default())).map(|_| ()),
    });
    match res {
        Ok(()) => {
            audit("activity-feel", &id);
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => bad(e),
    }
}

pub fn router(rt: Arc<Runtime>) -> Router {
    Router::new()
        .route("/api/v1/stav", get(overview))
        .route("/api/v1/stav/{date}", put(put_checkin).delete(delete_checkin))
        .route("/api/v1/aktivity/{id}/pocit", put(put_feel))
        .with_state(rt)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    #[test]
    fn skore() {
        let s = |v: &[(&str, f64)]| score(&v.iter().map(|(k, x)| (k.to_string(), *x)).collect());
        assert_eq!(s(&[("energy", 5.0), ("mood", 5.0)]), Some(100.0));
        assert_eq!(s(&[("energy", 1.0)]), Some(0.0));
        assert_eq!(s(&[("energy", 3.0), ("sleep", 4.0)]), Some(63.0));
        assert_eq!(s(&[]), None);
    }

    #[test]
    fn checkin_a_pocit() {
        let dir = std::env::temp_dir().join(format!("peaka-wellness-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let rt = Runtime::new(Store::open(&dir).unwrap(), vec![]).unwrap();
        let row = checkin_row("2026-03-02", &json!({"energy": 4, "muscles": "2", "sick": true, "note": " rýma "})).unwrap();
        rt.store.upsert(&WELLNESS, row).unwrap();
        // druhý zápis téhož dne přepíše první
        rt.store.upsert(&WELLNESS, checkin_row("2026-03-02", &json!({"energy": 5})).unwrap()).unwrap();
        let all = load(&rt).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!((all[0].scales.get("energy"), all[0].sick, all[0].score), (Some(&5.0), false, Some(100.0)));
        assert!(checkin_row("2026-03-02", &json!({"energy": 6})).is_err());
        assert!(checkin_row("2026-03-02", &json!({"energy": 2.5})).is_err());
        assert!(checkin_row("2026-03-02", &json!({})).is_err());
        assert!(checkin_row("2.3.2026", &json!({"energy": 3})).is_err());
        assert!(checkin_row("2099-01-01", &json!({"energy": 3})).is_err());

        assert!(feel_row("a:1", &json!({"rpe": 11})).is_err());
        assert!(feel_row("a:1", &json!({"rpe": "", "feeling": ""})).unwrap().is_none());
        rt.store.upsert(&ACTIVITY_FEEL, feel_row("a:1", &json!({"rpe": "7", "feeling": "těžké nohy"})).unwrap().unwrap()).unwrap();
        let f = feel_of(&rt, "a:1", None).unwrap().unwrap();
        assert_eq!((f.rpe, f.feeling.as_str(), f.source.as_str()), (Some(7.0), "těžké nohy", "activity"));
        assert!(feel_of(&rt, "a:2", None).unwrap().is_none());
        let _ = std::fs::remove_dir_all(dir);
    }
}
