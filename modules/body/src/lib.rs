//! Modul `body` (#112): složení těla (bioimpedance) s historií.
//!
//! Měření jdou do kanonické tabulky `body_composition`: ručně, nebo z obrázku protokolu přes OCR
//! (Tesseract, viz [`ocr`]). Import nic neukládá, jen vrátí návrh k ruční kontrole. Mazat jde jen
//! vlastní záznamy (zdroj `body`).
pub mod ocr;

use anyhow::{bail, Result};
use axum::{
    body::Bytes,
    extract::{DefaultBodyLimit, Path as UrlPath, State},
    http::StatusCode,
    response::{IntoResponse, Json, Response},
    routing::{get, post},
    Router,
};
use chrono::NaiveDate;
use polars::prelude::*;
use peaka_core::{
    audit::audit,
    module::{Capability, Card, Manifest, Module, NavEntry},
    runtime::Runtime,
    schema::{record_id, BODY_COMPOSITION, DEFAULT_ATHLETE, SOURCE_MANUAL, WEIGHT},
    web::{col_f64, col_str},
};
use serde::Serialize;
use std::{collections::BTreeMap, sync::Arc};

pub const ID: &str = "body";

static MANIFEST: Manifest = Manifest {
    id: ID,
    name: peaka_core::tr!("Složení těla"),
    description: peaka_core::tr!("Měření složení těla (hmotnost, tuk, svalová hmota, viscerální tuk…) s vývojem v čase; ruční zápis nebo import z obrázku protokolu (OCR)."),
    version: 1,
    capabilities: &[Capability::View],
    config: &[],
    permissions: &["body:read", "body:write"],
    nav: &[NavEntry { label: peaka_core::tr!("Složení těla"), path: "", place: peaka_core::module::NavPlace::Analysis, icon: "scale" }],
    default_enabled: true,
};

/// Číselné sloupce měření s popisky a jednotkami (pořadí = pořadí ve formuláři).
pub const METRICS: &[(&str, &str, &str)] = &[
    ("weight_kg", peaka_core::tr!("Hmotnost"), "kg"),
    ("body_fat_pct", peaka_core::tr!("Tělesný tuk"), "%"),
    ("fat_mass_kg", peaka_core::tr!("Tuk"), "kg"),
    ("muscle_mass_kg", peaka_core::tr!("Svalová hmota (SLM)"), "kg"),
    ("lean_mass_kg", peaka_core::tr!("Hmota bez tuku (LBM)"), "kg"),
    ("water_kg", peaka_core::tr!("Voda (TBW)"), "kg"),
    ("protein_kg", peaka_core::tr!("Proteiny"), "kg"),
    ("minerals_kg", peaka_core::tr!("Minerály"), "kg"),
    ("bmi", peaka_core::tr!("BMI"), ""),
    ("visceral_level", peaka_core::tr!("Viscerální tuk (hladina)"), ""),
    ("visceral_area_cm2", peaka_core::tr!("Viscerální tuk (plocha)"), "cm²"),
    ("waist_cm", peaka_core::tr!("Obvod pasu"), "cm"),
    ("whr", peaka_core::tr!("Poměr pas/boky (WHR)"), ""),
    ("bmr_kcal", peaka_core::tr!("Bazální metabolismus"), "kcal"),
    ("tee_kcal", peaka_core::tr!("Celkový denní výdej"), "kcal"),
    ("body_age", peaka_core::tr!("Metabolický věk"), peaka_core::tr!("let")),
    ("impedance", peaka_core::tr!("Impedance"), "Ω"),
    ("height_cm", peaka_core::tr!("Výška"), "cm"),
];

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Measurement {
    pub id: String,
    pub source: String,
    pub date: String,
    pub values: BTreeMap<String, f64>,
    pub note: String,
}

pub fn load(rt: &Runtime) -> Result<Vec<Measurement>> {
    let Some(df) = rt.store.read(&BODY_COMPOSITION)? else {
        return Ok(vec![]);
    };
    let (ids, src, date, note) = (col_str(&df, "id"), col_str(&df, "source"), col_str(&df, "date"), col_str(&df, "note"));
    let cols: Vec<(&str, Vec<Option<f64>>)> = METRICS.iter().map(|(k, _, _)| (*k, col_f64(&df, k))).collect();
    let mut out: Vec<Measurement> = (0..df.height())
        .map(|i| Measurement {
            id: ids[i].clone(),
            source: src[i].clone(),
            date: date[i].clone(),
            values: cols.iter().filter_map(|(k, v)| v[i].map(|x| (k.to_string(), x))).collect(),
            note: note[i].clone(),
        })
        .collect();
    out.sort_by(|a, b| b.date.cmp(&a.date).then(a.id.cmp(&b.id)));
    Ok(out)
}

/// Doplní BMI k měřením s hmotností a bez BMI: z výšky v měření, jinak z profilu sportovce (#244).
pub fn fill_bmi(m: &mut [Measurement], profile_height_cm: Option<f64>) {
    for x in m.iter_mut() {
        if x.values.contains_key("bmi") {
            continue;
        }
        let (Some(w), Some(h)) = (x.values.get("weight_kg").copied(), x.values.get("height_cm").copied().or(profile_height_cm)) else { continue };
        if h > 0.0 {
            x.values.insert("bmi".into(), (w / (h / 100.0).powi(2) * 10.0).round() / 10.0);
        }
    }
}

/// Řádek ručního měření; id podle data, takže druhý zápis téhož dne přepíše první.
pub fn manual_row(v: &serde_json::Value) -> Result<DataFrame> {
    let date = v.get("date").and_then(|d| d.as_str()).unwrap_or("").trim();
    let Ok(d) = NaiveDate::parse_from_str(date, "%Y-%m-%d") else {
        bail!(peaka_core::tr!("Datum měření ve tvaru RRRR-MM-DD."));
    };
    let note = v.get("note").and_then(|n| n.as_str()).unwrap_or("").trim();
    if note.chars().count() > 300 {
        bail!(peaka_core::tr!("Poznámka je delší než 300 znaků."));
    }
    let mut cols = vec![
        Column::new("id".into(), [record_id(ID, &d.to_string())]),
        Column::new("athlete_id".into(), [DEFAULT_ATHLETE]),
        Column::new("source".into(), [ID]),
        Column::new("date".into(), [d.to_string()]),
        Column::new("note".into(), [note]),
    ];
    let mut any = false;
    for (k, label, _) in METRICS {
        let x = match v.get(*k) {
            None | Some(serde_json::Value::Null) => None,
            Some(serde_json::Value::Number(n)) => n.as_f64(),
            Some(serde_json::Value::String(s)) if s.trim().is_empty() => None,
            Some(serde_json::Value::String(s)) => match s.trim().replace(',', ".").parse::<f64>() {
                Ok(x) => Some(x),
                Err(_) => bail!(peaka_core::trf!("{label}: není číslo.")),
            },
            Some(_) => bail!(peaka_core::trf!("{label}: není číslo.")),
        };
        if let Some(x) = x {
            if !x.is_finite() || x <= 0.0 || x > 10_000.0 {
                bail!(peaka_core::trf!("{label}: nesmyslná hodnota."));
            }
            any = true;
        }
        cols.push(Column::new((*k).into(), [x]));
    }
    if !any {
        bail!(peaka_core::tr!("Vyplň aspoň jednu hodnotu."));
    }
    Ok(DataFrame::new(cols)?)
}

#[derive(Serialize)]
struct Data {
    metrics: Vec<MetricInfo>,
    measurements: Vec<Measurement>,
    can_write: bool,
    ocr: bool,
}
#[derive(Serialize)]
struct MetricInfo {
    key: &'static str,
    label: &'static str,
    unit: &'static str,
}

fn json_err(code: StatusCode, msg: String) -> Response {
    (code, Json(serde_json::json!({ "error": msg }))).into_response()
}

async fn data_route(State(rt): State<Arc<Runtime>>) -> Response {
    // obvykle už zjištěno při startu; jinak počkat mimo asynchronní vlákna (#242)
    let ocr = tokio::task::spawn_blocking(ocr::available).await.unwrap_or(false);
    let height = peaka_core::athlete::resolve(&rt).ok().and_then(|p| p.num("height_cm"));
    match load(&rt).map(|mut m| {
        fill_bmi(&mut m, height);
        m
    }) {
        Ok(m) => Json(Data {
            metrics: METRICS.iter().map(|(key, label, unit)| MetricInfo { key, label, unit }).collect(),
            measurements: m,
            can_write: peaka_core::auth::may("body:write"),
            ocr,
        })
        .into_response(),
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")),
    }
}

async fn data_create(State(rt): State<Arc<Runtime>>, Json(v): Json<serde_json::Value>) -> Response {
    match manual_row(&v).and_then(|row| rt.store.upsert(&BODY_COMPOSITION, row)) {
        Ok(_) => {
            audit("body-ulozeno", v.get("date").and_then(|d| d.as_str()).unwrap_or(""));
            StatusCode::CREATED.into_response()
        }
        Err(e) => json_err(StatusCode::BAD_REQUEST, e.to_string()),
    }
}

async fn data_delete(State(rt): State<Arc<Runtime>>, UrlPath(id): UrlPath<String>) -> Response {
    if !id.starts_with(&format!("{ID}:")) {
        return json_err(StatusCode::BAD_REQUEST, peaka_core::tr!("Smazat jde jen měření zapsané tady.").into());
    }
    match rt.store.delete_ids(&BODY_COMPOSITION, std::slice::from_ref(&id)) {
        Ok(_) => {
            audit("body-smazano", &id);
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")),
    }
}

/// Váha jako jedna řada (#245): denní body (poslední vážení dne) se 7denním průměrem a zdrojem.
#[derive(Serialize)]
struct WeightData {
    points: Vec<WeightPoint>,
    /// Kolik vážení je celkem (všechny zdroje, i víc za den).
    count: usize,
    can_write: bool,
}
#[derive(Serialize)]
struct WeightPoint {
    #[serde(flatten)]
    w: peaka_core::weight::WeighIn,
    avg7: Option<f64>,
}

async fn weight_route(State(rt): State<Arc<Runtime>>) -> Response {
    match peaka_core::weight::all(&rt) {
        Ok(all) => {
            let daily = peaka_core::weight::daily(&all);
            let avg = peaka_core::weight::rolling_avg(&daily, 7);
            Json(WeightData {
                count: all.len(),
                points: daily.into_iter().zip(avg).map(|(w, avg7)| WeightPoint { w, avg7 }).collect(),
                can_write: peaka_core::auth::may("body:write"),
            })
            .into_response()
        }
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")),
    }
}

async fn weight_create(State(rt): State<Arc<Runtime>>, Json(v): Json<serde_json::Value>) -> Response {
    let s = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    let kg = match v.get("kg") {
        Some(serde_json::Value::Number(n)) => n.as_f64(),
        Some(serde_json::Value::String(x)) => x.trim().replace(',', ".").parse().ok(),
        _ => None,
    };
    let Some(kg) = kg else {
        return json_err(StatusCode::BAD_REQUEST, peaka_core::tr!("Váha musí být mezi 25 a 250 kg.").into());
    };
    match peaka_core::weight::manual_row(&s("date"), &s("time"), kg).and_then(|row| rt.store.upsert(&WEIGHT, row)) {
        Ok(_) => {
            // hodnota je osobní: do auditu jen den
            audit("vaha-ulozeno", &s("date"));
            StatusCode::CREATED.into_response()
        }
        Err(e) => json_err(StatusCode::BAD_REQUEST, e.to_string()),
    }
}

async fn weight_delete(State(rt): State<Arc<Runtime>>, UrlPath(id): UrlPath<String>) -> Response {
    if !id.starts_with(&format!("{SOURCE_MANUAL}:")) {
        return json_err(StatusCode::BAD_REQUEST, peaka_core::tr!("Smazat jde jen vážení zapsané tady.").into());
    }
    match rt.store.delete_ids(&WEIGHT, std::slice::from_ref(&id)) {
        Ok(_) => {
            audit("vaha-smazano", &id);
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")),
    }
}

/// Dlaždice váhy na přehled: poslední hodnota, 7denní průměr a změna průměru za 30 dní (od 3 vážení).
pub fn weight_card(all: &[peaka_core::weight::WeighIn]) -> Option<Card> {
    if all.len() <= 2 {
        return None;
    }
    let daily = peaka_core::weight::daily(all);
    let avg = peaka_core::weight::rolling_avg(&daily, 7);
    let last = daily.last()?;
    let d = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok();
    let now = avg.last().copied().flatten();
    let cutoff = d(&last.date)? - chrono::Duration::days(30);
    let before = daily.iter().zip(&avg).rev().find(|(w, _)| d(&w.date).is_some_and(|x| x <= cutoff)).and_then(|(_, a)| *a);
    // čísla s desetinnou čárkou; celá poznámka je jedna šablona, ať ji web přeloží (#220)
    let dec = |x: f64| format!("{x:.1}").replace('.', ",");
    let note = match (now, before) {
        (Some(a), Some(b)) => {
            let ch = a - b;
            let sign = if ch > 0.05 { "+" } else if ch < -0.05 { "−" } else { "±" };
            peaka_core::trf!("7denní průměr {prumer} kg · {zmena} kg za 30 dní", prumer = dec(a), zmena = format!("{sign}{}", dec(ch.abs())))
        }
        (Some(a), None) => peaka_core::trf!("7denní průměr {prumer} kg", prumer = dec(a)),
        _ => String::new(),
    };
    Some(Card {
        module: "",
        title: peaka_core::tr!("Váha").into(),
        value: format!("{:.1}", last.kg),
        unit: "kg".into(),
        note,
        tone: "",
        href: format!("/m/{ID}"),
        permission: Some("body:read"),
    })
}

/// Obrázek protokolu v těle požadavku → návrh hodnot (nic se neukládá).
async fn import(body: Bytes) -> Response {
    if body.is_empty() {
        return json_err(StatusCode::BAD_REQUEST, peaka_core::tr!("Chybí obrázek.").into());
    }
    match tokio::task::spawn_blocking(move || ocr::recognize(&body)).await {
        Ok(Ok(r)) => Json(r).into_response(),
        Ok(Err(e)) => json_err(StatusCode::BAD_REQUEST, format!("{e:#}")),
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

pub struct Body;

impl Module for Body {
    fn manifest(&self) -> &'static Manifest {
        &MANIFEST
    }
    fn cards(&self, rt: &Runtime) -> Vec<Card> {
        peaka_core::weight::all(rt).ok().and_then(|a| weight_card(&a)).into_iter().collect()
    }
    fn router(&self, rt: Arc<Runtime>) -> Option<Router> {
        ocr::warm_up();
        Some(
            Router::new()
                .route("/data", get(data_route).post(data_create))
                .route("/data/{id}", axum::routing::delete(data_delete))
                .route("/import", post(import).layer(DefaultBodyLimit::max(15 * 1024 * 1024)))
                .route("/vaha", get(weight_route).post(weight_create))
                .route("/vaha/{id}", axum::routing::delete(weight_delete))
                .with_state(rt),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use peaka_core::store::Store;
    use serde_json::json;

    #[test]
    fn dlazdice_vahy() {
        let w = |date: &str, kg: f64| peaka_core::weight::WeighIn { id: date.into(), date: date.into(), time: String::new(), kg, source: "manual".into(), origin: String::new() };
        assert!(weight_card(&[w("2026-03-01", 80.0), w("2026-03-02", 79.8)]).is_none(), "do dvou vážení nic");
        let c = weight_card(&[w("2026-02-01", 81.0), w("2026-02-02", 81.2), w("2026-03-05", 79.9), w("2026-03-06", 79.7)]).unwrap();
        assert_eq!((c.value.as_str(), c.unit.as_str()), ("79.7", "kg"));
        assert_eq!(c.note, "7denní průměr 79,8 kg · −1,3 kg za 30 dní");
    }

    #[test]
    fn rucni_mereni() {
        let r = manual_row(&json!({"date": "2026-03-01", "weight_kg": "80,5", "body_fat_pct": 18, "whr": ""})).unwrap();
        assert_eq!(col_str(&r, "id"), ["body:2026-03-01"]);
        assert_eq!(col_f64(&r, "weight_kg"), [Some(80.5)]);
        assert_eq!(col_f64(&r, "body_fat_pct"), [Some(18.0)]);
        assert_eq!(col_f64(&r, "whr"), [None]);
        assert!(manual_row(&json!({"date": "1.3.2026", "weight_kg": 80})).is_err());
        assert!(manual_row(&json!({"date": "2026-03-01"})).is_err(), "bez hodnot");
        assert!(manual_row(&json!({"date": "2026-03-01", "weight_kg": "osmdesát"})).is_err());
        assert!(manual_row(&json!({"date": "2026-03-01", "weight_kg": -1})).is_err());
    }

    #[test]
    fn historie_a_mazani() {
        let dir = std::env::temp_dir().join(format!("peaka-body-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let rt = Runtime::with_env(Store::open(&dir).unwrap(), vec![Arc::new(Body)], Box::new(|_| None)).unwrap();
        for (d, w) in [("2026-01-10", 82.0), ("2026-03-01", 80.0), ("2026-01-10", 81.5)] {
            rt.store.upsert(&BODY_COMPOSITION, manual_row(&json!({"date": d, "weight_kg": w})).unwrap()).unwrap();
        }
        let m = load(&rt).unwrap();
        assert_eq!(m.iter().map(|m| m.date.as_str()).collect::<Vec<_>>(), ["2026-03-01", "2026-01-10"], "nejnovější první, den jen jednou");
        assert_eq!(m[1].values["weight_kg"], 81.5);
        rt.store.delete_ids(&BODY_COMPOSITION, &["body:2026-03-01".to_string()]).unwrap();
        assert_eq!(load(&rt).unwrap().len(), 1);
        let mut m = load(&rt).unwrap();
        fill_bmi(&mut m, Some(180.0));
        assert_eq!(m[0].values.get("bmi"), Some(&25.2), "81,5 kg a 180 cm z profilu");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
