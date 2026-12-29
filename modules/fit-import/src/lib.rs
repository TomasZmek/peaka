//! Modul `fit-import`: aktivita ze souboru FIT (hodinky) nebo GPX (trasa) bez Garmin účtu (#31).
//!
//! Soubor se nahraje ve webu (`POST /m/fit-import/import`), modul z něj uloží aktivitu, časovou řadu
//! a kola. Id aktivity je z otisku souboru, takže stejný soubor podruhé nic nezdvojí. Stejná aktivita
//! z Garminu se v přehledech nezdvojí díky párování duplicit podle pořadí důvěry zdrojů.
pub mod fit;
pub mod gpx;
pub mod parsed;

use anyhow::{bail, Result};
use axum::{
    body::Bytes,
    extract::{DefaultBodyLimit, Path as UrlPath, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{delete, get, post},
    Json, Router,
};
use chrono::Datelike;
use parsed::Parsed;
use polars::prelude::*;
use peaka_core::{
    audit::audit,
    auth::may,
    jobs::Event,
    manual::ACTIVITY_TYPES,
    module::{Capability, Manifest, Module, NavEntry},
    runtime::Runtime,
    schema::{record_id, ACTIVITIES, ACTIVITY_LAPS, DEFAULT_ATHLETE},
    web::{col_f64, col_str},
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub const ID: &str = "fit-import";
const MAX_BYTES: usize = 30 * 1024 * 1024;

static MANIFEST: Manifest = Manifest {
    id: ID,
    name: peaka_core::tr!("Import souboru"),
    description: peaka_core::tr!("Aktivita ze souboru FIT (z hodinek) nebo GPX (trasa) bez Garmin účtu: souhrn, časová řada a kola."),
    version: 1,
    capabilities: &[Capability::ActivitySource],
    config: &[],
    permissions: &["fit-import:read", "fit-import:write"],
    nav: &[NavEntry { label: peaka_core::tr!("Import souboru"), path: "", place: peaka_core::module::NavPlace::Page("/activities"), icon: "upload" }],
    default_enabled: true,
};

pub(crate) fn type_label(typ: &str) -> &'static str {
    let l = ACTIVITY_TYPES.iter().find(|(k, _)| *k == typ).map(|(_, l)| *l).unwrap_or("aktivita");
    match l {
        "běh" => "Běh",
        "trailový běh" => "Trailový běh",
        "běh na pásu" => "Běh na pásu",
        "kolo" => "Kolo",
        "chůze" => "Chůze",
        "turistika" => "Turistika",
        "plavání" => "Plavání",
        "posilování" => "Posilování",
        _ => "Aktivita",
    }
}

/// FIT nebo GPX podle obsahu.
pub fn parse(bytes: &[u8]) -> Result<Parsed> {
    if bytes.is_empty() {
        bail!(peaka_core::tr!("soubor je prázdný"));
    }
    if fit::is_fit(bytes) {
        return fit::parse(bytes);
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]).to_lowercase();
    if head.contains("<gpx") {
        return gpx::parse(bytes);
    }
    bail!(peaka_core::tr!("neznámý formát: nahraj .fit z hodinek nebo .gpx s trasou"))
}

/// Otisk souboru = `external_id` (stejný soubor = stejná aktivita).
pub fn fingerprint(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// Uloží aktivitu, časovou řadu a kola. Vrací (id, zda už byla uložená).
pub fn store(rt: &Runtime, bytes: &[u8], p: &Parsed) -> Result<(String, bool)> {
    let ext = fingerprint(bytes);
    let id = record_id(ID, &ext);
    let existed = rt
        .store
        .read(&ACTIVITIES)?
        .is_some_and(|df| col_str(&df, "id").contains(&id));
    let d = p.start.date();
    let w = d.iso_week();
    let speed = match (p.distance_m, p.duration_s) {
        (Some(m), Some(s)) if s > 0.0 => Some(m / s),
        _ => None,
    };
    let row = df!(
        "id" => [id.clone()], "athlete_id" => [DEFAULT_ATHLETE], "source" => [ID], "external_id" => [ext],
        "start" => [p.start.format("%Y-%m-%d %H:%M:%S").to_string()], "date" => [d.to_string()],
        "week" => [format!("{}-W{:02}", w.year(), w.week())], "month" => [format!("{}-{:02}", d.year(), d.month())],
        "name" => [p.name.clone()], "type" => [p.typ.clone()], "distance_m" => [p.distance_m], "duration_s" => [p.duration_s],
        "avg_hr" => [p.avg_hr], "max_hr" => [p.max_hr], "elevation_m" => [p.elevation_m], "kcal" => [p.kcal], "avg_speed" => [speed]
    )?;
    if !p.points.is_empty() {
        let n = p.points.len();
        let pt = &p.points;
        let st = df!(
            "athlete_id" => vec![DEFAULT_ATHLETE; n], "activity_id" => vec![id.clone(); n],
            "t" => pt.iter().map(|x| x.t).collect::<Vec<_>>(),
            "hr" => pt.iter().map(|x| x.hr).collect::<Vec<_>>(),
            "speed" => pt.iter().map(|x| x.speed).collect::<Vec<_>>(),
            "elevation" => pt.iter().map(|x| x.ele).collect::<Vec<_>>(),
            "cadence" => pt.iter().map(|x| x.cad).collect::<Vec<_>>(),
            "distance_m" => pt.iter().map(|x| x.dist).collect::<Vec<_>>(),
            "lat" => pt.iter().map(|x| x.lat).collect::<Vec<_>>(),
            "lon" => pt.iter().map(|x| x.lon).collect::<Vec<_>>(),
        )?;
        rt.store.write_stream(&id, st)?;
    }
    if !p.laps.is_empty() {
        let n = p.laps.len();
        let l = &p.laps;
        let laps = df!(
            "athlete_id" => vec![DEFAULT_ATHLETE; n], "activity_id" => vec![id.clone(); n],
            "lap" => (1..=n as i64).collect::<Vec<_>>(),
            "start_offset_s" => l.iter().map(|x| x.start_offset_s).collect::<Vec<_>>(),
            "distance_m" => l.iter().map(|x| x.distance_m).collect::<Vec<_>>(),
            "duration_s" => l.iter().map(|x| x.duration_s).collect::<Vec<_>>(),
            "avg_hr" => l.iter().map(|x| x.avg_hr).collect::<Vec<_>>(),
            "max_hr" => l.iter().map(|x| x.max_hr).collect::<Vec<_>>(),
            "avg_speed" => l.iter().map(|x| x.avg_speed).collect::<Vec<_>>(),
            "intensity" => l.iter().map(|x| x.intensity.clone()).collect::<Vec<_>>(),
            "avg_cadence" => l.iter().map(|x| x.avg_cadence).collect::<Vec<_>>(),
        )?;
        rt.store.replace(&ACTIVITY_LAPS, col("activity_id").eq(lit(id.clone())), laps)?;
    }
    rt.store.upsert(&ACTIVITIES, row)?;
    Ok((id, existed))
}

#[derive(Serialize)]
struct Imported {
    id: String,
    name: String,
    start: String,
    #[serde(rename = "type")]
    typ: String,
    distance_m: Option<f64>,
    duration_s: Option<f64>,
    points: usize,
    laps: usize,
    already: bool,
}

#[derive(Serialize)]
struct Item {
    id: String,
    date: String,
    name: String,
    #[serde(rename = "type")]
    typ: String,
    distance_m: Option<f64>,
    duration_s: Option<f64>,
}

#[derive(Serialize)]
struct Data {
    items: Vec<Item>,
    can_write: bool,
}

fn json_err(code: StatusCode, msg: String) -> Response {
    (code, Json(serde_json::json!({ "error": msg }))).into_response()
}

async fn import(State(rt): State<Arc<Runtime>>, body: Bytes) -> Response {
    let res = tokio::task::spawn_blocking(move || -> Result<Imported> {
        let p = parse(&body)?;
        let (id, already) = store(&rt, &body, &p)?;
        if !already {
            rt.publish(Event::ActivitiesImported { source: ID.into(), count: 1 });
        }
        Ok(Imported {
            id,
            name: p.name.clone(),
            start: p.start.format("%Y-%m-%d %H:%M").to_string(),
            typ: p.typ.clone(),
            distance_m: p.distance_m,
            duration_s: p.duration_s,
            points: p.points.len(),
            laps: p.laps.len(),
            already,
        })
    })
    .await;
    match res {
        Ok(Ok(r)) => {
            audit("aktivita-ze-souboru", &r.id);
            Json(r).into_response()
        }
        Ok(Err(e)) => json_err(StatusCode::BAD_REQUEST, format!("{e:#}")),
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

fn list(rt: &Runtime) -> Result<Vec<Item>> {
    let Some(df) = rt.store.read(&ACTIVITIES)? else { return Ok(vec![]) };
    let df = df.lazy().filter(col("source").eq(lit(ID))).sort(["start"], SortMultipleOptions::default().with_order_descending(true)).collect()?;
    let (id, date, name, ty) = (col_str(&df, "id"), col_str(&df, "date"), col_str(&df, "name"), col_str(&df, "type"));
    let (dist, dur) = (col_f64(&df, "distance_m"), col_f64(&df, "duration_s"));
    Ok((0..df.height())
        .map(|i| Item { id: id[i].clone(), date: date[i].clone(), name: name[i].clone(), typ: ty[i].clone(), distance_m: dist[i], duration_s: dur[i] })
        .collect())
}

async fn data(State(rt): State<Arc<Runtime>>) -> Response {
    match list(&rt) {
        Ok(items) => Json(Data { items, can_write: may("fit-import:write") }).into_response(),
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")),
    }
}

/// Smaže importovanou aktivitu i s časovou řadou a koly (jen ze zdroje tohoto modulu).
pub fn remove(rt: &Runtime, id: &str) -> Result<()> {
    if !id.starts_with(&format!("{ID}:")) {
        bail!(peaka_core::tr!("tahle aktivita není ze souboru"));
    }
    let ids = [id.to_string()];
    if rt.store.delete_ids(&ACTIVITIES, &ids)? == 0 {
        bail!("aktivita neexistuje");
    }
    if rt.store.read(&ACTIVITY_LAPS)?.is_some() {
        rt.store.replace(&ACTIVITY_LAPS, col("activity_id").eq(lit(id)), DataFrame::empty())?;
    }
    let _ = std::fs::remove_file(rt.store.stream_path(id));
    Ok(())
}

async fn data_delete(State(rt): State<Arc<Runtime>>, UrlPath(id): UrlPath<String>) -> Response {
    match remove(&rt, &id) {
        Ok(()) => {
            audit("data-smazano", &format!("activities {id}"));
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => json_err(StatusCode::BAD_REQUEST, format!("{e:#}")),
    }
}

pub struct FitImport;

impl Module for FitImport {
    fn manifest(&self) -> &'static Manifest {
        &MANIFEST
    }
    fn router(&self, rt: Arc<Runtime>) -> Option<Router> {
        Some(
            Router::new()
                .route("/data", get(data))
                .route("/data/{id}", delete(data_delete))
                .route("/import", post(import).layer(DefaultBodyLimit::max(MAX_BYTES)))
                .with_state(rt),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use peaka_core::store::Store;

    #[test]
    fn import_a_smazani() {
        let dir = std::env::temp_dir().join(format!("peaka-fit-import-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let rt = Runtime::with_env(Store::open(&dir).unwrap(), vec![Arc::new(FitImport)], Box::new(|_| None)).unwrap();
        let b = fit::tests::sample();
        let p = parse(&b).unwrap();
        let (id, already) = store(&rt, &b, &p).unwrap();
        assert!(!already && id.starts_with("fit-import:"));
        assert_eq!(store(&rt, &b, &p).unwrap(), (id.clone(), true), "stejný soubor podruhé = stejná aktivita");
        let acts = rt.store.read(&ACTIVITIES).unwrap().unwrap();
        assert_eq!(acts.height(), 1);
        assert_eq!(col_str(&acts, "name"), ["Běh ze souboru"]);
        assert_eq!(col_f64(&acts, "avg_speed")[0].map(|s| (s * 1000.0).round()), Some(3333.0));
        assert_eq!(rt.store.read_stream(&id).unwrap().unwrap().height(), 3);
        assert_eq!(rt.store.read(&ACTIVITY_LAPS).unwrap().unwrap().height(), 2);
        assert_eq!(list(&rt).unwrap().len(), 1);
        assert!(remove(&rt, "garmin-bridge:1").is_err(), "cizí aktivitu nesmaže");
        remove(&rt, &id).unwrap();
        assert_eq!(rt.store.read(&ACTIVITIES).unwrap().unwrap().height(), 0);
        assert_eq!(rt.store.read(&ACTIVITY_LAPS).unwrap().unwrap().height(), 0);
        assert!(!rt.store.has_stream(&id));
        assert!(parse(b"ahoj").unwrap_err().to_string().contains("neznámý formát"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
