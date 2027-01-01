//! Modul `garmin-bridge`: aktivity a denní zdraví z Garmin Connect přes Python most.
//!
//! Most (services/garmin-bridge) drží jediné přihlášení ke Garminu; modul ho jen volá,
//! data převádí do kanonických tabulek a ukládá pod zdrojem `garmin-bridge`.
mod client;
pub mod push;

pub use client::{activities_df, laps_df, scheduled, scheduled_df, stream_df, weather_df, Garmin, SOURCE, WATCH_TARGET};

use anyhow::Result;
use chrono::{Duration, Local, NaiveDate};
use peaka_core::{
    jobs::{self, BoxFuture, Event, JobOutcome, JobSpec},
    module::{Capability, ConfigField, Manifest, Module, ModuleConfig},
    runtime::Runtime,
    schema::{ACTIVITIES, ACTIVITY_LAPS, ACTIVITY_WEATHER, DEFAULT_ATHLETE, HEALTH_DAILY, PROFILE, RACES, WEIGHT, WORKOUT_STATUS},
    web::{col_f64, col_str},
};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration as StdDuration,
};

/// Most odmítá kratší klíč (viz services/garmin-bridge/server.py).
const MIN_KEY_LEN: usize = 32;
const INTERVAL: StdDuration = StdDuration::from_secs(30 * 60);

static MANIFEST: Manifest = Manifest {
    id: SOURCE,
    name: peaka_core::tr!("Garmin (Python most)"),
    description: peaka_core::tr!("Aktivity, denní zdraví a tréninky v kalendáři z Garmin Connect přes službu garmin-connect (knihovna garminconnect)."),
    version: 1,
    capabilities: &[Capability::ActivitySource, Capability::HealthSource, Capability::WorkoutTarget],
    config: &[
        ConfigField {
            key: "url",
            label: peaka_core::tr!("Adresa mostu"),
            env: "GARMIN_URL",
            secret: false,
            required: true,
            default: Some("http://garmin-connect:8000"),
        },
        ConfigField { key: "api_key", label: peaka_core::tr!("API klíč mostu"), env: "GARMIN_API_KEY", secret: true, required: true, default: None },
        ConfigField {
            key: "sync_from",
            label: peaka_core::tr!("Historie od (RRRR-MM-DD, jen první synchronizace)"),
            env: "SYNC_FROM",
            secret: false,
            required: false,
            default: None,
        },
        ConfigField {
            key: "push",
            label: peaka_core::tr!("Tréninky do hodinek (vypnuto / nasucho / zapisovat)"),
            env: "GARMIN_PUSH",
            secret: false,
            required: false,
            default: Some("nasucho"),
        },
        ConfigField {
            key: "device_id",
            label: peaka_core::tr!("Hodinky pro odeslání (deviceId; prázdné = jediné nebo hlavní zařízení)"),
            env: "GARMIN_DEVICE_ID",
            secret: false,
            required: false,
            default: None,
        },
    ],
    permissions: &["garmin:sync"],
    nav: &[],
    default_enabled: true,
};

pub struct GarminBridge {
    http: reqwest::Client,
    /// Pauza mezi dny zdraví, ať most (a Garmin) nezahltíme.
    pause: StdDuration,
    fails: Fails,
    /// Zdraví za 30 dní už jednou doplněné (#341); jen v paměti, do restartu.
    backfilled: Arc<std::sync::atomic::AtomicBool>,
}

impl GarminBridge {
    pub fn new() -> Result<Self> {
        Ok(GarminBridge { http: reqwest::Client::builder().timeout(StdDuration::from_secs(120)).build()?, pause: StdDuration::from_millis(300), fails: Fails::default(), backfilled: Default::default() })
    }

}

fn client(http: &reqwest::Client, cfg: &ModuleConfig) -> Garmin {
    Garmin {
        base: cfg.get("url").unwrap_or_default().trim_end_matches('/').to_string(),
        key: cfg.get("api_key").unwrap_or_default().to_string(),
        http: http.clone(),
    }
}

/// Okno kalendáře Garminu: týden zpět a šest týdnů dopředu (most povolí nejvýš 90 dní).
const CAL_BACK: i64 = 7;
const CAL_AHEAD: i64 = 42;

/// Tréninky naplánované v kalendáři Garminu (i ty, které tam poslalo n8n). Okno se pokaždé
/// nahradí celé, takže zmizí i tréninky, které někdo z kalendáře odebral.
async fn sync_calendar(rt: Arc<Runtime>, sc: Garmin) -> Result<JobOutcome> {
    let today = Local::now().date_naive();
    let (from, to) = (today - Duration::days(CAL_BACK), today + Duration::days(CAL_AHEAD));
    let items = scheduled(&sc.get(&format!("/calendar?start={from}&end={to}")).await?);
    use polars::prelude::{col, lit};
    let (f, t) = (from.to_string(), to.to_string());
    let old = col("target")
        .eq(lit(WATCH_TARGET))
        .and(col("state").eq(lit("scheduled")))
        .and(col("date").gt_eq(lit(f.as_str())))
        .and(col("date").lt_eq(lit(t.as_str())));
    rt.store.replace(&WORKOUT_STATUS, old, scheduled_df(&items)?)?;
    Ok(JobOutcome { records: items.len() as i64, message: peaka_core::trf!("tréninky v kalendáři Garminu {from} až {to}: {n}", n = items.len()) })
}

/// Aktivity: první běh stáhne historii (od `sync_from`, jinak rok zpět), další jen posledních 14 dní.
async fn sync_activities(rt: Arc<Runtime>, sc: Garmin) -> Result<JobOutcome> {
    let today = Local::now().date_naive();
    // Bez jediné hodnoty VO2max (data z doby před #24) se historie stáhne znovu, ať se doplní.
    let from = if rt.store.exists(&ACTIVITIES) && has_vo2max(&rt) {
        today - Duration::days(14)
    } else {
        rt.config(SOURCE)
            .get("sync_from")
            .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
            .unwrap_or_else(|| today - Duration::days(365))
    };
    let acts = client::fetch_activities(&sc, from, today).await?;
    let n = acts.height();
    rt.store.upsert(&ACTIVITIES, acts)?;
    rt.publish(Event::ActivitiesImported { source: SOURCE.into(), count: n });
    Ok(JobOutcome { records: n as i64, message: format!("aktivity od {from}: {n}") })
}

fn has_vo2max(rt: &Runtime) -> bool {
    rt.store.read(&ACTIVITIES).ok().flatten().is_some_and(|df| col_f64(&df, "vo2max").iter().any(Option::is_some))
}

/// Profil sportovce z nastavení účtu Garmin (#244): pohlaví, narození, výška, váha, VO2max, práh.
/// Jádro uloží jen změny; ruční hodnoty v Peace mají přednost.
async fn sync_athlete(rt: Arc<Runtime>, sc: Garmin) -> Result<JobOutcome> {
    let today = Local::now().date_naive().to_string();
    let vals = client::athlete_profile(&sc.get("/profile").await?);
    if vals.is_empty() {
        return Ok(JobOutcome { records: 0, message: peaka_core::tr!("Garmin profil nevrátil").into() });
    }
    let n = peaka_core::athlete::save_source(&rt, SOURCE, &today, &vals)?;
    // hodnoty jsou osobní: do výsledku jobu jen počty
    Ok(JobOutcome { records: n as i64, message: peaka_core::trf!("profil sportovce: {n} změn z {m} údajů", m = vals.len()) })
}

/// Vážení z Garminu (#245): poprvé rok zpět, pak 30 dní. Okno se nahradí celé, takže vážení smazané
/// v Garmin Connect zmizí i z Peaky. Hodnoty jsou osobní: do výsledku jobu jen počet.
async fn sync_weight(rt: Arc<Runtime>, sc: Garmin) -> Result<JobOutcome> {
    use polars::prelude::*;
    let today = Local::now().date_naive();
    let have = rt.store.read(&WEIGHT)?.is_some_and(|df| col_str(&df, "source").iter().any(|s| s == SOURCE));
    let from = today - Duration::days(if have { 30 } else { 365 });
    let df = client::weigh_ins(&sc.get(&format!("/weigh-ins?start={from}&end={today}")).await?)?;
    let n = df.height();
    // nahradit od začátku okna, nebo od nejstaršího vráceného dne, kdyby most vrátil víc
    let first = col_str(&df, "date").into_iter().min().filter(|d| *d < from.to_string()).unwrap_or_else(|| from.to_string());
    let old = col("source").eq(lit(SOURCE)).and(col("date").gt_eq(lit(first)));
    rt.store.replace(&WEIGHT, old, df)?;
    Ok(JobOutcome { records: n as i64, message: peaka_core::trf!("vážení: {n}") })
}

/// Predikce závodních časů z Garminu do profilu (`pred_5k` … `pred_marathon`, sekundy).
/// Nový řádek jen při změně, takže v profilu vzniká historie predikcí.
async fn sync_predictions(rt: Arc<Runtime>, sc: Garmin) -> Result<JobOutcome> {
    let today = Local::now().date_naive();
    let v = sc.get("/race-predictions").await?;
    let Some((day, vals)) = client::predictions(&v, today) else {
        return Ok(JobOutcome { records: 0, message: peaka_core::tr!("Garmin predikce nevrátil").into() });
    };
    let latest = latest_profile(&rt)?;
    let changed: Vec<(&str, f64)> = vals.into_iter().filter(|(k, s)| latest.get(*k).is_none_or(|old| (old - s).abs() >= 1.0)).collect();
    if changed.is_empty() {
        return Ok(JobOutcome { records: 0, message: peaka_core::tr!("predikce beze změny").into() });
    }
    let n = changed.len();
    let df = polars::df!(
        "athlete_id" => vec![DEFAULT_ATHLETE; n], "source" => vec![SOURCE; n],
        "key" => changed.iter().map(|(k, _)| *k).collect::<Vec<_>>(), "valid_from" => vec![day.clone(); n],
        "value_json" => changed.iter().map(|(_, s)| format!("{s:.0}")).collect::<Vec<_>>()
    )?;
    rt.store.upsert(&PROFILE, df)?;
    Ok(JobOutcome { records: n as i64, message: peaka_core::trf!("změněné predikce: {n} (k {day})") })
}

/// Nejstarší rok historie závodů (ochrana před tisíci požadavky při velmi starém `sync_from`).
const RACE_HISTORY_YEARS: i64 = 10;

/// Závody z kalendáře Garminu (#144): celá historie od `sync_from` (aspoň rok zpět, nejvýš 10 let) a rok dopředu,
/// po ročních blocích (most bere nejvýš 366 dní). Závody, které z Garminu zmizely, se v tomto období smažou.
async fn sync_races(rt: Arc<Runtime>, sc: Garmin) -> Result<JobOutcome> {
    use polars::prelude::*;
    let today = Local::now().date_naive();
    let year_back = today - Duration::days(365);
    let from = rt
        .config(SOURCE)
        .get("sync_from")
        .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
        .map_or(year_back, |d| d.min(year_back))
        .max(today - Duration::days(365 * RACE_HISTORY_YEARS));
    let to = today + Duration::days(365);
    let (mut events, mut total, mut start) = (vec![], 0usize, from);
    while start <= to {
        let end = (start + Duration::days(365)).min(to);
        let v = sc.get(&format!("/events?start={start}&end={end}")).await?;
        total += client::event_items(&v).len();
        events.extend(client::race_events(&v));
        start = end + Duration::days(1);
    }
    let mut seen = std::collections::HashSet::new();
    events.retain(|e| seen.insert(e.id.clone()));
    let n = events.len();
    // události, které nejsou závod nebo jsou neúplné (bez id či data), se jen spočítají (#258)
    let skipped = total.saturating_sub(n);
    let note = |e: &client::RaceEvent| {
        let mut parts = vec![];
        if e.primary {
            parts.push(peaka_core::tr!("hlavní závod v Garminu").to_string());
        }
        if let Some(l) = &e.location {
            parts.push(l.clone());
        }
        // „; “: web překládá části zvlášť (ts)
        parts.join("; ")
    };
    let df = df!(
        "id" => events.iter().map(|e| peaka_core::schema::record_id(SOURCE, &e.id)).collect::<Vec<_>>(),
        "athlete_id" => vec![DEFAULT_ATHLETE; n],
        "source" => vec![SOURCE; n],
        "external_id" => events.iter().map(|e| e.id.clone()).collect::<Vec<_>>(),
        "date" => events.iter().map(|e| e.date.clone()).collect::<Vec<_>>(),
        "name" => events.iter().map(|e| e.name.clone()).collect::<Vec<_>>(),
        "distance_m" => events.iter().map(|e| e.distance_m).collect::<Vec<_>>(),
        "goal_time_s" => events.iter().map(|e| e.goal_time_s).collect::<Vec<_>>(),
        "note" => events.iter().map(note).collect::<Vec<_>>(),
    )?;
    let window = col("source").eq(lit(SOURCE)).and(col("date").gt_eq(lit(from.to_string()))).and(col("date").lt_eq(lit(to.to_string())));
    rt.store.replace(&RACES, window, df)?;
    let next = events.iter().filter(|e| e.date >= today.to_string()).min_by(|a, b| a.date.cmp(&b.date));
    Ok(JobOutcome {
        records: n as i64,
        message: {
            let m = match next {
                Some(e) => peaka_core::trf!("{n} závodů, nejbližší {datum} {nazev}", datum = e.date, nazev = e.name),
                None => peaka_core::trf!("{n} závodů, žádný nadcházející"),
            };
            if skipped > 0 {
                format!("{m}; {}", peaka_core::trf!("přeskočeno {k} událostí (ne závod)", k = skipped))
            } else {
                m
            }
        },
    })
}

/// Kolik dní dopředu se tréninky posílají (od zítřka; dnešní se už nemění).
const PUSH_AHEAD: i64 = 13;

/// Tréninky z plánu do kalendáře Garminu a hodinek (#106). Režim `nasucho` jen spočítá akce
/// a zapíše je do `workout_status` jako `pending`; `zapisovat` je provede.
async fn sync_push(rt: Arc<Runtime>, sc: Garmin, mode: String, device: Option<i64>) -> Result<JobOutcome> {
    use polars::prelude::*;
    use peaka_core::{schema::WORKOUTS, watch_api, workout::Workout, zones::Timeline};
    let write = match mode.as_str() {
        "vypnuto" | "off" => return Ok(JobOutcome { records: 0, message: peaka_core::tr!("odesílání do hodinek je vypnuté").into() }),
        "zapisovat" | "zapis" | "on" => true,
        "nasucho" | "dry" | "" => false,
        x => anyhow::bail!(peaka_core::trf!("neznámý režim odesílání {x:?} (vypnuto / nasucho / zapisovat)")),
    };
    let today = Local::now().date_naive();
    let (from, to) = ((today + Duration::days(1)).to_string(), (today + Duration::days(PUSH_AHEAD)).to_string());
    let plans: HashMap<String, watch_api::Item> = watch_api::items(&rt, &from, &to)?
        .into_iter()
        .filter(|i| i.kind == "Běh" && (i.status == "planned" || i.status == "modified"))
        .map(|i| (i.id.clone(), i))
        .collect();
    let Some(wdf) = rt.store.read(&WORKOUTS)? else {
        return Ok(JobOutcome { records: 0, message: peaka_core::tr!("žádné převedené tréninky").into() });
    };
    let tl = Timeline::load(&rt);
    let (wid, pid, name, steps, status, reason, phash) = (
        col_str(&wdf, "id"),
        col_str(&wdf, "plan_entry_id"),
        col_str(&wdf, "name"),
        col_str(&wdf, "steps_json"),
        col_str(&wdf, "status"),
        col_str(&wdf, "reason"),
        col_str(&wdf, "plan_hash"),
    );
    let (mut ready, mut review) = (vec![], vec![]);
    // Trénink, podle kterého se položka plánu odeslala (lokální parser, nebo AI, #30).
    let mut wids: HashMap<String, String> = HashMap::new();
    for i in peaka_core::workout::chosen_rows(&pid, &col_str(&wdf, "source"), &status) {
        let Some(p) = plans.get(&pid[i]) else { continue };
        wids.insert(pid[i].clone(), wid[i].clone());
        if status[i] != "ok" {
            review.push((p.date.clone(), reason[i].clone()));
            continue;
        }
        let (zones, _) = watch_api::zones(&tl, &p.date);
        let built = serde_json::from_str::<Vec<peaka_core::workout::Step>>(&steps[i])
            .map_err(anyhow::Error::from)
            .and_then(|s| push::garmin_workout(&Workout { name: name[i].clone(), steps: s }, &zones));
        match built {
            Ok(w) => {
                let zsig: Vec<String> = zones.iter().map(|z| format!("{}-{}", z.low, z.high)).collect();
                ready.push(push::Ready {
                    plan_id: p.id.clone(),
                    date: p.date.clone(),
                    text: p.text.clone(),
                    name: name[i].clone(),
                    hash: push::hash(&format!("{}|{}", phash[i], zsig.join(","))),
                    workout: w,
                });
            }
            Err(e) => review.push((p.date.clone(), e.to_string())),
        }
    }
    ready.sort_by(|a, b| a.date.cmp(&b.date));
    let cal_to = (today + Duration::days(PUSH_AHEAD + 14)).to_string();
    let cal = push::cal_entries(&sc.get(&format!("/calendar?start={today}&end={cal_to}")).await?);
    let actions = push::decide(&ready, &cal);
    let device = match (write, device) {
        (true, None) => sc.get("/devices").await.ok().as_ref().and_then(push::pick_device),
        (_, d) => d,
    };
    let now = Local::now().format("%Y-%m-%dT%H:%M:%S").to_string();
    let (mut rows, mut n_create, mut n_update, mut n_same, mut n_fail) = (vec![], 0, 0, 0, 0);
    for (p, a) in ready.iter().zip(&actions) {
        let wid = wids.get(&p.plan_id).cloned().unwrap_or_else(|| peaka_core::schema::record_id("plan-parser", &p.plan_id));
        let (state, ext, err): (&str, Option<String>, Option<String>) = match a {
            push::Action::Skip(r) if r == "beze změny" => {
                n_same += 1;
                continue;
            }
            push::Action::Skip(r) => {
                n_fail += 1;
                ("failed", None, Some(r.clone()))
            }
            _ if !write => {
                if matches!(a, push::Action::Create { .. }) { n_create += 1 } else { n_update += 1 }
                let what = match a {
                    push::Action::Create { .. } => peaka_core::tr!("vytvořit").to_string(),
                    push::Action::Update { move_to: Some(d), .. } => peaka_core::trf!("přepsat a přesunout na {d}"),
                    _ => peaka_core::tr!("přepsat").to_string(),
                };
                ("pending", None, Some(format!("nasucho: {what}")))
            }
            push::Action::Create { date } => match push_create(&sc, p, date, device).await {
                Ok(id) => {
                    n_create += 1;
                    ("sent", Some(id.to_string()), None)
                }
                Err(e) => {
                    n_fail += 1;
                    ("failed", None, Some(e.to_string()))
                }
            },
            push::Action::Update { workout_id, schedule_id, move_to } => match push_update(&sc, p, *workout_id, *schedule_id, move_to.as_deref(), device).await {
                Ok(()) => {
                    n_update += 1;
                    ("sent", Some(workout_id.to_string()), None)
                }
                Err(e) => {
                    n_fail += 1;
                    ("failed", None, Some(e.to_string()))
                }
            },
        };
        rows.push((wid, ext, p.date.clone(), state, err, p.name.clone()));
    }
    if !rows.is_empty() {
        let n = rows.len();
        let df = df!(
            "athlete_id" => vec![DEFAULT_ATHLETE; n],
            "workout_id" => rows.iter().map(|r| r.0.clone()).collect::<Vec<_>>(),
            "target" => vec![WATCH_TARGET; n],
            "external_id" => rows.iter().map(|r| r.1.clone()).collect::<Vec<_>>(),
            "date" => rows.iter().map(|r| r.2.clone()).collect::<Vec<_>>(),
            "state" => rows.iter().map(|r| r.3.to_string()).collect::<Vec<_>>(),
            "sent_at" => vec![now.clone(); n],
            "error" => rows.iter().map(|r| r.4.clone()).collect::<Vec<_>>(),
            "name" => rows.iter().map(|r| r.5.clone()).collect::<Vec<_>>(),
            "sport" => vec!["running"; n],
        )?;
        rt.store.upsert(&WORKOUT_STATUS, df)?;
    }
    if write && n_create + n_update > 0 {
        // kalendář v aplikaci Peaka hned ukáže, co je v hodinkách
        let _ = sync_calendar(rt.clone(), sc).await;
    }
    // části odděluje „; “: web každou přeloží zvlášť (#220)
    let mut parts = vec![if write {
        peaka_core::trf!("vytvořit {n_create}, přepsat {n_update}, beze změny {n_same}")
    } else {
        peaka_core::trf!("nasucho: vytvořit {n_create}, přepsat {n_update}, beze změny {n_same}")
    }];
    if n_fail > 0 {
        parts.push(peaka_core::trf!("nejde {n_fail}"));
    }
    if !review.is_empty() {
        let dates = review.iter().map(|r| r.0.as_str()).collect::<Vec<_>>().join(", ");
        parts.push(peaka_core::trf!("ke kontrole {n} ({dates})", n = review.len()));
    }
    if write && device.is_none() && n_create + n_update > 0 {
        parts.push(peaka_core::tr!("hodinky neurčené, trénink je jen v kalendáři Garminu").into());
    }
    Ok(JobOutcome { records: (n_create + n_update) as i64, message: parts.join("; ") })
}

async fn push_create(sc: &Garmin, p: &push::Ready, date: &str, device: Option<i64>) -> Result<i64> {
    use reqwest::Method;
    let created = sc.send(Method::POST, "/workouts", &push::with_marker(p)).await?;
    let id = created.get("workoutId").and_then(|v| v.as_i64().or_else(|| v.as_str()?.parse().ok())).ok_or_else(|| anyhow::anyhow!(peaka_core::tr!("most nevrátil workoutId")))?;
    sc.send(Method::POST, &format!("/workouts/{id}/schedule"), &serde_json::json!({ "date": date })).await?;
    if let Some(d) = device {
        sc.send(Method::POST, &format!("/workouts/{id}/push"), &serde_json::json!({ "deviceId": d })).await?;
    }
    Ok(id)
}

async fn push_update(sc: &Garmin, p: &push::Ready, workout_id: i64, schedule_id: i64, move_to: Option<&str>, device: Option<i64>) -> Result<()> {
    use reqwest::Method;
    sc.send(Method::PUT, &format!("/workouts/{workout_id}"), &push::with_marker(p)).await?;
    if let Some(d) = move_to {
        sc.send(Method::PUT, &format!("/calendar/{schedule_id}"), &serde_json::json!({ "date": d })).await?;
    }
    if let Some(d) = device {
        sc.send(Method::POST, &format!("/workouts/{workout_id}/push"), &serde_json::json!({ "deviceId": d })).await?;
    }
    Ok(())
}

/// Nastavení tepových zón z Garminu do profilu (#122); nový záznam jen při změně.
/// Jádro je použije, když pro daný den není laktátový test.
async fn sync_hr_zones(rt: Arc<Runtime>, sc: Garmin) -> Result<JobOutcome> {
    let v = sc.get("/hr-zones").await?;
    let Some((from, max, note)) = client::hr_zones(&v) else {
        return Ok(JobOutcome { records: 0, message: peaka_core::tr!("Garmin nevrátil použitelné zóny").into() });
    };
    let z = peaka_core::zones::ZoneSet { from, max, note, ..Default::default() };
    let today = Local::now().date_naive().to_string();
    Ok(if peaka_core::zones::save_garmin(&rt, SOURCE, &today, &z)? {
        JobOutcome { records: 1, message: peaka_core::trf!("nové nastavení zón od {today}") }
    } else {
        JobOutcome { records: 0, message: peaka_core::tr!("zóny beze změny").into() }
    })
}

/// Nejnovější predikce z Garminu uložené v profilu.
fn latest_profile(rt: &Runtime) -> Result<std::collections::HashMap<String, f64>> {
    use polars::prelude::*;
    let mut out = std::collections::HashMap::new();
    let Some(df) = rt.store.read(&PROFILE)? else { return Ok(out) };
    let df = df.lazy().filter(col("source").eq(lit(SOURCE))).sort(["valid_from"], Default::default()).collect()?;
    for (k, v) in col_str(&df, "key").into_iter().zip(col_str(&df, "value_json")) {
        if let Ok(s) = v.trim().parse::<f64>() {
            out.insert(k, s);
        }
    }
    Ok(out)
}

/// Zdraví: první běh 30 dní zpět, další jen poslední 3 dny (Garmin data dopočítává se zpožděním).
/// Klíč profilu se souhrnem training statusu z Garminu (#247).
pub const TRAINING_STATUS_KEY: &str = "garmin.training_status";
/// Klíč profilu s poslední běžeckou tolerancí z Garminu (#252).
pub const RUNNING_TOLERANCE_KEY: &str = "garmin.running_tolerance";

/// Uloží JSON hodnotu do profilu pod `key`, jen když se od poslední liší.
fn save_profile_json(rt: &Runtime, key: &str, day: &str, ts: &serde_json::Value) -> Result<()> {
    use polars::prelude::*;
    let latest = rt.store.read(&PROFILE)?.and_then(|df| {
        let (k, s, vf, v) = (col_str(&df, "key"), col_str(&df, "source"), col_str(&df, "valid_from"), col_str(&df, "value_json"));
        (0..df.height()).filter(|i| k[*i] == key && s[*i] == SOURCE).max_by(|a, b| vf[*a].cmp(&vf[*b])).map(|i| v[i].clone())
    });
    let new = ts.to_string();
    if latest.as_deref() == Some(new.as_str()) {
        return Ok(());
    }
    let df = df!("athlete_id" => [DEFAULT_ATHLETE], "source" => [SOURCE], "key" => [key], "valid_from" => [day], "value_json" => [new])?;
    rt.store.upsert(&PROFILE, df)?;
    Ok(())
}

async fn sync_health(rt: Arc<Runtime>, sc: Garmin, pause: StdDuration, backfilled: Arc<std::sync::atomic::AtomicBool>) -> Result<JobOutcome> {
    let today = Local::now().date_naive();
    // po přidání metrik (#247 kroky, #341 kalorie) doplnit posledních 30 dní, dokud žádný den nové
    // hodnoty nemá; nejvýš jednou za běh aplikace, kdyby je Garmin vůbec nevracel
    let has = |df: &polars::prelude::DataFrame, c: &str| col_f64(df, c).iter().any(Option::is_some);
    let has_new = rt.store.read(&HEALTH_DAILY)?.is_some_and(|df| has(&df, "steps") && (has(&df, "kcal_total") || has(&df, "worn_s")));
    let backfill = !has_new && !backfilled.swap(true, std::sync::atomic::Ordering::Relaxed);
    let days = if backfill { 30 } else { 3 };
    let (mut ok, mut failed) = (0, 0);
    for i in 0..days {
        match client::fetch_wellness_day(&sc, today - Duration::days(i)).await {
            Ok(df) => {
                rt.store.upsert(&HEALTH_DAILY, df)?;
                ok += 1;
            }
            Err(_) => failed += 1,
        }
        tokio::time::sleep(pause).await;
    }
    if ok == 0 {
        anyhow::bail!(peaka_core::trf!("žádný den zdraví se nepodařilo načíst ({failed} chyb)"));
    }
    // training status a cílová pásma zátěže do profilu (jen při změně)
    if let Some(ts) = sc.get(&format!("/wellness/training-status?day={today}")).await.ok().as_ref().and_then(client::training_status_summary) {
        save_profile_json(&rt, TRAINING_STATUS_KEY, &today.to_string(), &ts)?;
    }
    // běžecká tolerance (nárazová zátěž proti snesitelné) za poslední týden, uloží se poslední den s daty
    let week = today - Duration::days(6);
    if let Some(rt_) = sc.get(&format!("/running-tolerance?start={week}&end={today}")).await.ok().as_ref().and_then(client::running_tolerance) {
        save_profile_json(&rt, RUNNING_TOLERANCE_KEY, &today.to_string(), &rt_)?;
    }
    rt.publish(Event::HealthUpdated { source: SOURCE.into(), count: ok });
    Ok(JobOutcome { records: ok as i64, message: peaka_core::trf!("dny zdraví: {ok}, chyb: {failed}") })
}

/// Kolik aktivit za jeden běh jobu `detaily` (Garmin nezahlcovat; zbytek doběhne příště).
/// Při běhu každých 30 minut to je zhruba 1000 aktivit denně, celá historie se tak doplní postupně.
const DETAILS_PER_RUN: usize = 20;
/// Od kolika neúspěšných pokusů hlásit aktivitu jako „opakovaně selhává“.
const DETAILS_REPORT_FAILS: u32 = 3;

/// Neúspěšné pokusy o detail podle id aktivity (jen v paměti, do restartu).
type Fails = Arc<Mutex<HashMap<String, u32>>>;

/// Kola a časové řady k aktivitám z Garminu, které je ještě nemají: nejnovější první, postupně
/// celá historie. Zapsaná řada (i prázdná) značí „staženo“, takže se aktivita nestahuje znovu.
async fn sync_details(rt: Arc<Runtime>, sc: Garmin, pause: StdDuration, fails: Fails) -> Result<JobOutcome> {
    let Some(df) = rt.store.read(&ACTIVITIES)? else {
        return Ok(JobOutcome { records: 0, message: peaka_core::tr!("zatím žádné aktivity").into() });
    };
    use polars::prelude::*;
    let df = df
        .lazy()
        .filter(col("source").eq(lit(SOURCE)))
        .sort(["start"], SortMultipleOptions::default().with_order_descending(true))
        .collect()?;
    let tries = |id: &str| fails.lock().unwrap_or_else(|e| e.into_inner()).get(id).copied().unwrap_or(0);
    let mut missing: Vec<(u32, String, String)> = col_str(&df, "id")
        .into_iter()
        .zip(col_str(&df, "external_id"))
        .filter(|(id, _)| !rt.store.has_stream(id))
        .map(|(id, ext)| (tries(&id), id, ext))
        .collect();
    // nejdřív bez neúspěchů (stabilní řazení drží nejnovější první); selhávající jdou na konec fronty,
    // takže neblokují ostatní, a výpadek mostu je natrvalo nevyřadí
    missing.sort_by_key(|m| m.0);
    let flaky = missing.iter().filter(|m| m.0 >= DETAILS_REPORT_FAILS).count();
    let todo: Vec<(String, String)> = missing.iter().take(DETAILS_PER_RUN).map(|(_, id, ext)| (id.clone(), ext.clone())).collect();
    let mut failed_ids = vec![];
    let (mut ok, mut failed, mut last_err) = (0, 0, String::new());
    for (id, ext) in &todo {
        let res: Result<()> = async {
            let splits = sc.get(&format!("/activities/{ext}/splits")).await?;
            let details = sc.get(&format!("/activities/{ext}/details")).await?;
            let laps = laps_df(id, &splits)?;
            if laps.height() > 0 {
                rt.store.upsert(&ACTIVITY_LAPS, laps)?;
            }
            rt.store.write_stream(id, stream_df(id, &details)?)?;
            Ok(())
        }
        .await;
        if res.is_ok() {
            fetch_weather(&rt, &sc, id, ext).await;
        }
        match res {
            Ok(()) => ok += 1,
            Err(e) => {
                failed += 1;
                failed_ids.push(id.clone());
                last_err = format!("{id}: {e:#}");
            }
        }
        tokio::time::sleep(pause).await;
    }
    // počasí doplnit i u starších aktivit z posledních týdnů (#329)
    let have: std::collections::HashSet<String> =
        rt.store.read(&ACTIVITY_WEATHER)?.map(|w| col_str(&w, "activity_id").into_iter().collect()).unwrap_or_default();
    let since = (Local::now().date_naive() - Duration::days(WEATHER_DAYS)).to_string();
    let backfill: Vec<(String, String)> = col_str(&df, "id")
        .into_iter()
        .zip(col_str(&df, "external_id"))
        .zip(col_str(&df, "date"))
        .filter(|((id, _), d)| *d >= since && !have.contains(id) && rt.store.has_stream(id))
        .map(|(pair, _)| pair)
        .take(WEATHER_PER_RUN)
        .collect();
    for (id, ext) in &backfill {
        fetch_weather(&rt, &sc, id, ext).await;
        tokio::time::sleep(pause).await;
    }
    {
        let mut f = fails.lock().unwrap_or_else(|e| e.into_inner());
        for id in failed_ids {
            *f.entry(id).or_default() += 1;
        }
    }
    if ok == 0 && failed > 0 {
        anyhow::bail!(peaka_core::trf!("žádný detail aktivity se nepodařilo stáhnout ({failed} chyb, poslední {last_err})"));
    }
    let left = missing.len() - ok;
    // části odděluje „; “: web každou přeloží zvlášť (#220)
    let mut parts = vec![peaka_core::trf!("detaily aktivit: {ok}, chyb: {failed}, zbývá: {left}")];
    if flaky > 0 {
        parts.push(peaka_core::trf!("opakovaně selhává: {flaky}"));
    }
    if failed > 0 {
        parts.push(peaka_core::trf!("poslední chyba: {last_err}"));
    }
    Ok(JobOutcome { records: ok as i64, message: parts.join("; ") })
}

/// Jak daleko zpět doplnit počasí k aktivitám, které ho ještě nemají.
const WEATHER_DAYS: i64 = 30;
const WEATHER_PER_RUN: usize = 10;

/// Počasí k aktivitě; chyba mostu se jen přeskočí (zkusí se příště), prázdná odpověď uloží prázdný řádek.
async fn fetch_weather(rt: &Runtime, sc: &Garmin, id: &str, ext: &str) {
    let Ok(v) = sc.get(&format!("/activities/{ext}/weather")).await else { return };
    if let Ok(df) = weather_df(id, &v) {
        let _ = rt.store.upsert(&ACTIVITY_WEATHER, df);
    }
}

impl Module for GarminBridge {
    fn manifest(&self) -> &'static Manifest {
        &MANIFEST
    }

    fn check(&self, cfg: &ModuleConfig) -> Result<()> {
        let missing = cfg.missing(&MANIFEST);
        if !missing.is_empty() {
            anyhow::bail!(peaka_core::trf!("chybí nastavení: {pole}", pole = missing.join(", ")));
        }
        if cfg.get("api_key").is_some_and(|k| k.len() < MIN_KEY_LEN) {
            anyhow::bail!(peaka_core::trf!("GARMIN_API_KEY je kratší než {MIN_KEY_LEN} znaků, most ho odmítne"));
        }
        if let Some(d) = cfg.get("sync_from") {
            NaiveDate::parse_from_str(d, "%Y-%m-%d").map_err(|_| anyhow::anyhow!(peaka_core::trf!("sync_from není datum RRRR-MM-DD: {d}")))?;
        }
        Ok(())
    }

    /// Po importu nových aktivit hned stáhnout jejich detaily (grafy a mapu), nečekat na další běh.
    fn on_event(&self, rt: &Arc<Runtime>, event: &Event) -> BoxFuture<()> {
        let fresh = matches!(event, Event::ActivitiesImported { source, count } if source == SOURCE && *count > 0);
        // přesunutý trénink (#251) hned do hodinek, nečekat na plánovač; režim (nasucho) hlídá job sám
        let moved = matches!(event, Event::PlanMoved { .. });
        let rt = rt.clone();
        Box::pin(async move {
            if fresh {
                // ve vlastní úloze: stahování trvá, smyčka událostí nesmí čekat
                tokio::spawn(async move { jobs::run_job(&rt, SOURCE, "detaily").await });
            } else if moved {
                tokio::spawn(async move {
                    // běží-li job právě teď, přesun by v něm už nemusel být: zkusit ještě jednou za chvíli
                    if matches!(jobs::run_job(&rt, SOURCE, "hodinky").await, jobs::RunResult::Skipped) {
                        tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                        jobs::run_job(&rt, SOURCE, "hodinky").await;
                    }
                });
            }
        })
    }

    fn jobs(&self) -> Vec<JobSpec> {
        let (http, http2, http3, http4, http5, http6, http7, pause) =
            (self.http.clone(), self.http.clone(), self.http.clone(), self.http.clone(), self.http.clone(), self.http.clone(), self.http.clone(), self.pause);
        let (http8, http9, http10) = (self.http.clone(), self.http.clone(), self.http.clone());
        let (fails, backfilled) = (self.fails.clone(), self.backfilled.clone());
        vec![
            JobSpec::new("aktivity", peaka_core::tr!("Aktivity z Garminu"), INTERVAL, move |rt| {
                let sc = client(&http, &rt.config(SOURCE));
                sync_activities(rt, sc)
            }),
            JobSpec::new("zdravi", peaka_core::tr!("Denní zdraví z Garminu"), INTERVAL, move |rt| {
                let sc = client(&http2, &rt.config(SOURCE));
                sync_health(rt, sc, pause, backfilled.clone())
            }),
            JobSpec::new("detaily", peaka_core::tr!("Kola a časové řady aktivit"), INTERVAL, move |rt| {
                let sc = client(&http3, &rt.config(SOURCE));
                sync_details(rt, sc, pause, fails.clone())
            }),
            JobSpec::new("predikce", peaka_core::tr!("Predikce závodních časů z Garminu"), INTERVAL * 12, move |rt| {
                let sc = client(&http4, &rt.config(SOURCE));
                sync_predictions(rt, sc)
            }),
            JobSpec::new("profil", peaka_core::tr!("Profil sportovce z Garminu"), INTERVAL * 12, move |rt| {
                let sc = client(&http9, &rt.config(SOURCE));
                sync_athlete(rt, sc)
            }),
            JobSpec::new("vaha", peaka_core::tr!("Vážení z Garminu"), INTERVAL * 4, move |rt| {
                let sc = client(&http10, &rt.config(SOURCE));
                sync_weight(rt, sc)
            }),
            JobSpec::new("zony", peaka_core::tr!("Tepové zóny z nastavení Garminu"), INTERVAL * 12, move |rt| {
                let sc = client(&http6, &rt.config(SOURCE));
                sync_hr_zones(rt, sc)
            }),
            JobSpec::new("kalendar", peaka_core::tr!("Tréninky v kalendáři Garminu"), INTERVAL, move |rt| {
                let sc = client(&http5, &rt.config(SOURCE));
                sync_calendar(rt, sc)
            }),
            JobSpec::new("zavody", peaka_core::tr!("Závody z kalendáře Garminu"), INTERVAL * 4, move |rt| {
                let sc = client(&http8, &rt.config(SOURCE));
                sync_races(rt, sc)
            }),
            JobSpec::new("hodinky", peaka_core::tr!("Tréninky z plánu do hodinek"), INTERVAL, move |rt| {
                let cfg = rt.config(SOURCE);
                let sc = client(&http7, &cfg);
                let (mode, device) = (cfg.get("push").unwrap_or("nasucho").trim().to_lowercase(), cfg.get("device_id").and_then(|d| d.trim().parse().ok()));
                sync_push(rt, sc, mode, device)
            }),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{extract::Query, http::HeaderMap, routing::get, Json, Router};
    use polars::prelude::df;
    use peaka_core::{jobs, store::Store};
    use serde_json::json;

    const KEY: &str = "kkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkk";

    /// Falešný most se syntetickými daty: kontroluje Bearer klíč a balí odpověď do `{data}`.
    async fn fake_bridge() -> String {
        fn auth(h: &HeaderMap) -> bool {
            h.get("authorization").and_then(|v| v.to_str().ok()) == Some(&format!("Bearer {KEY}"))
        }
        // počítadlo volání kalendáře, vlastní pro každý falešný most
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let app = Router::new()
            .route(
                "/activities/by-date",
                get(|h: HeaderMap, Query(q): Query<HashMap<String, String>>| async move {
                    if !auth(&h) {
                        return (axum::http::StatusCode::UNAUTHORIZED, Json(json!({"error": "unauthorized"})));
                    }
                    let start = q.get("start").cloned().unwrap_or_default();
                    (
                        axum::http::StatusCode::OK,
                        Json(json!({"data": [{
                            "activityId": 1001, "activityName": "Syntetický běh", "startTimeLocal": format!("{start} 07:00:00"),
                            "activityType": {"typeKey": "running"}, "distance": 10000.0, "duration": 3000.0, "averageSpeed": 3.33
                        }]})),
                    )
                }),
            )
            .route(
                "/race-predictions",
                get(|| async {
                    Json(json!({"data": {"calendarDate": "2026-03-01", "time5K": 1490.0, "time10K": 3105.4,
                        "timeHalfMarathon": 6890.0, "timeMarathon": 0}}))
                }),
            )
            .route(
                "/hr-zones",
                get(|| async {
                    Json(json!({"data": [
                        {"sport": "DEFAULT", "trainingMethod": "HR_MAX", "zone1Floor": 100, "zone2Floor": 120, "zone3Floor": 135, "zone4Floor": 150, "zone5Floor": 160, "maxHeartRateUsed": 185},
                        {"sport": "RUNNING", "trainingMethod": "LACTATE_THRESHOLD", "zone1Floor": 110, "zone2Floor": 130, "zone3Floor": 144, "zone4Floor": 154, "zone5Floor": 160, "maxHeartRateUsed": 186}
                    ]}))
                }),
            )
            .route(
                "/activities/{id}/splits",
                get(|| async {
                    Json(json!({"data": {"lapDTOs": [
                        {"lapIndex": 1, "distance": 1000.0, "duration": 300.0, "averageHR": 140.0, "averageSpeed": 3.33},
                        {"lapIndex": 2, "distance": 1000.0, "duration": 290.0, "averageHR": 150.0}
                    ]}}))
                }),
            )
            .route(
                "/activities/{id}/weather",
                get(|| async { Json(json!({"data": {"temp": 68, "apparentTemp": 70, "dewPoint": 55, "relativeHumidity": 64, "windSpeed": 5,
                    "latitude": 50.0, "longitude": 14.0, "weatherTypeDTO": {"desc": "Fair"}}})) }),
            )
            .route(
                "/activities/{id}/details",
                get(|axum::extract::Path(id): axum::extract::Path<String>| async move {
                    if id.ends_with('3') {
                        return (axum::http::StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": "BRIDGE_INTERNAL_ERROR"})));
                    }
                    (
                        axum::http::StatusCode::OK,
                        Json(json!({"data": {
                            "metricDescriptors": [{"metricsIndex": 0, "key": "directHeartRate"}, {"metricsIndex": 2, "key": "sumDuration"},
                                                  {"metricsIndex": 1, "key": "directSpeed"}],
                            "activityDetailMetrics": [{"metrics": [120.0, 3.1, 0.0]}, {"metrics": [130.0, null, 5.0]}, {"metrics": [131.0]}]
                        }})),
                    )
                }),
            )
            .route(
                "/calendar",
                get(move |Query(q): Query<HashMap<String, String>>| async move {
                    // první volání dva tréninky, další už jen jeden (druhý někdo z kalendáře odebral)
                    let n = calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let from = NaiveDate::parse_from_str(&q["start"], "%Y-%m-%d").unwrap();
                    assert!(q.contains_key("end"));
                    let (d1, d2) = ((from + Duration::days(8)).to_string(), (from + Duration::days(9)).to_string());
                    let mut items = vec![json!({"workoutScheduleId": 501, "workoutId": 77, "date": d1, "workoutName": "Syntetické intervaly",
                        "sportTypeKey": "running"})];
                    if n == 0 {
                        items.push(json!({"id": 502, "workout": {"workoutId": 78, "workoutName": "Syntetický klus"}, "calendarDate": format!("{d2}T00:00:00")}));
                    }
                    Json(json!({"data": items}))
                }),
            )
            .route("/wellness/hrv", get(|| async { Json(json!({"data": {"hrvSummary": {"lastNightAvg": 50.0}}})) }))
            .route("/wellness/rhr", get(|| async { Json(json!({"data": null})) }))
            .route("/wellness/summary", get(|| async { Json(json!({"data": {"totalSteps": 9000}})) }))
            .route("/weigh-ins", get(|| async { Json(json!({"data": {"dailyWeightSummaries": [{"summaryDate": "2026-03-01", "allWeightMetrics": [{"samplePk": 1, "calendarDate": "2026-03-01", "weight": 77000.0}]}]}})) }))
            .route("/wellness/sleep", get(|| async { Json(json!({"data": {"dailySleepDTO": {"sleepTimeSeconds": 27000.0}}})) }))
            .route(
                "/wellness/readiness",
                get(|| async {
                    Json(json!({"data": [
                        {"timestamp": "2026-01-05T14:00:00.0", "score": 40, "inputContext": "UPDATE_REALTIME_VARIABLES"},
                        {"timestamp": "2026-01-05T05:30:00.0", "score": 70, "inputContext": "AFTER_WAKEUP_RESET"}
                    ]}))
                }),
            )
            .route(
                "/wellness/body-battery",
                get(|| async {
                    Json(json!({"data": [{"bodyBatteryValuesArray": [[0, 20], [1, 80]], "bodyBatteryValueDescriptorDTOList": [
                        {"bodyBatteryValueDescriptorIndex": 0, "bodyBatteryValueDescriptorKey": "timestamp"},
                        {"bodyBatteryValueDescriptorIndex": 1, "bodyBatteryValueDescriptorKey": "bodyBatteryLevel"}
                    ]}]}))
                }),
            );
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        format!("http://{addr}")
    }

    fn runtime(dir: &std::path::Path, url: String, key: &'static str) -> Arc<Runtime> {
        let m = GarminBridge { http: reqwest::Client::new(), pause: StdDuration::ZERO, fails: Fails::default(), backfilled: Default::default() };
        let env = move |k: &str| match k {
            "GARMIN_URL" => Some(url.clone()),
            "GARMIN_API_KEY" => Some(key.to_string()),
            "SYNC_FROM" => Some("2025-01-01".into()),
            _ => None,
        };
        Runtime::with_env(Store::open(dir).unwrap(), vec![Arc::new(m)], Box::new(env)).unwrap()
    }

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("peaka-gb-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn detail_defenzivne() {
        let empty = stream_df("garmin-bridge:1", &json!(null)).unwrap();
        assert_eq!(empty.height(), 0);
        assert_eq!(laps_df("garmin-bridge:1", &json!({"lapDTOs": "nic"})).unwrap().height(), 0);
        // čas z directTimestamp, když chybí sumDuration
        let v = json!({"metricDescriptors": [{"metricsIndex": 0, "key": "directTimestamp"}, {"metricsIndex": 1, "key": "directElevation"}],
                       "activityDetailMetrics": [{"metrics": [1000.0, 200.0]}, {"metrics": [4000.0, 201.0]}, {"metrics": [4000.0, 202.0]}]});
        let df = stream_df("garmin-bridge:1", &v).unwrap();
        assert_eq!(peaka_core::web::col_f64(&df, "t"), vec![Some(0.0), Some(3.0)]);
        assert_eq!(peaka_core::web::col_f64(&df, "elevation"), vec![Some(200.0), Some(201.0)]);
        let laps = laps_df("garmin-bridge:1", &json!({"lapDTOs": [{"duration": 100.0}, {"duration": 50.0}]})).unwrap();
        assert_eq!(peaka_core::web::col_f64(&laps, "start_offset_s"), vec![Some(0.0), Some(100.0)]);
        // typ úseku a kadence (#158): chybějící = null, typ velkými písmeny
        let laps = laps_df(
            "garmin-bridge:1",
            &json!({"lapDTOs": [{"intensityType": "interval", "averageRunCadence": 158.4}, {"intensityType": 3}, {}]}),
        )
        .unwrap();
        assert_eq!(peaka_core::web::col_str(&laps, "intensity"), vec!["INTERVAL", "", ""]);
        assert_eq!(peaka_core::web::col_f64(&laps, "avg_cadence"), vec![Some(158.4), None, None]);
    }

    #[test]
    fn parsuje_aktivity_defenzivne() {
        let items = vec![
            json!({"activityId": 1, "startTimeLocal": "2025-03-01 08:00:00", "distance": 5000.0}),
            json!({"activityName": "bez id"}),
            json!({"activityId": 2, "startTimeLocal": "nesmysl"}),
        ];
        let df = activities_df(&items).unwrap();
        assert_eq!(df.height(), 1);
        assert_eq!(peaka_core::web::col_str(&df, "id"), ["garmin-bridge:1"]);
        assert_eq!(peaka_core::web::col_str(&df, "type"), ["other"]);
    }

    #[tokio::test]
    async fn kratky_klic_modul_nezapne() {
        let d = tmp("short");
        let rt = runtime(&d, "http://127.0.0.1:1".into(), "kratky");
        assert!(!rt.is_enabled(SOURCE));
        assert!(matches!(rt.state(SOURCE), peaka_core::runtime::ModuleState::Error(e) if e.contains("32")));
    }

    #[tokio::test]
    async fn joby_ulozi_aktivity_a_zdravi() {
        let d = tmp("sync");
        let rt = runtime(&d, fake_bridge().await, KEY);
        assert!(rt.is_enabled(SOURCE));
        let mut rx = rt.subscribe();

        let r = jobs::run_job(&rt, SOURCE, "aktivity").await;
        assert!(matches!(r, jobs::RunResult::Ok(ref o) if o.records > 0), "{r:?}");
        let acts = rt.store.read(&ACTIVITIES).unwrap().unwrap();
        assert_eq!(peaka_core::web::col_str(&acts, "source")[0], SOURCE);
        assert!(matches!(rx.recv().await.unwrap(), Event::ActivitiesImported { count, .. } if count > 0));

        let r = jobs::run_job(&rt, SOURCE, "zdravi").await;
        assert!(matches!(r, jobs::RunResult::Ok(ref o) if o.records == 30), "{r:?}");
        let h = rt.store.read(&HEALTH_DAILY).unwrap().unwrap();
        assert_eq!(h.height(), 30);
        let hrv: Vec<Option<f64>> = peaka_core::web::col_f64(&h, "hrv_avg");
        assert!(hrv.iter().all(|v| *v == Some(50.0)));
        let rhr = peaka_core::web::col_f64(&h, "rhr");
        assert!(rhr.iter().all(Option::is_none), "chybějící hodnota zůstane null");
        assert!(peaka_core::web::col_f64(&h, "readiness").iter().all(|v| *v == Some(70.0)), "ranní připravenost");
        assert!(peaka_core::web::col_f64(&h, "bb_max").iter().all(|v| *v == Some(80.0)));
        assert!(peaka_core::web::col_f64(&h, "bb_min").iter().all(|v| *v == Some(20.0)));

        // detaily: kola a časová řada k nedávným aktivitám, podruhé už nic
        let r = jobs::run_job(&rt, SOURCE, "detaily").await;
        assert!(matches!(r, jobs::RunResult::Ok(ref o) if o.records > 0), "{r:?}");
        let laps = rt.store.read(&ACTIVITY_LAPS).unwrap().unwrap();
        assert!(laps.height() >= 2);
        let ids = col_str(&laps, "activity_id");
        let st = rt.store.read_stream(&ids[0]).unwrap().unwrap();
        assert_eq!(peaka_core::web::col_f64(&st, "t"), vec![Some(0.0), Some(5.0)], "řádek bez času se zahodí");
        assert_eq!(peaka_core::web::col_f64(&st, "speed"), vec![Some(3.1), None]);
        let r = jobs::run_job(&rt, SOURCE, "detaily").await;
        assert!(matches!(r, jobs::RunResult::Ok(ref o) if o.records == 0), "už staženo: {r:?}");

        // druhý běh zdraví už jen 3 dny
        let r = jobs::run_job(&rt, SOURCE, "zdravi").await;
        assert!(matches!(r, jobs::RunResult::Ok(ref o) if o.records == 3));

        // predikce: maraton 0 se zahodí, druhý běh beze změny nic nezapíše
        let r = jobs::run_job(&rt, SOURCE, "predikce").await;
        assert!(matches!(r, jobs::RunResult::Ok(ref o) if o.records == 3), "{r:?}");
        assert_eq!(latest_profile(&rt).unwrap()["pred_10k"], 3105.0);
        let r = jobs::run_job(&rt, SOURCE, "predikce").await;
        assert!(matches!(r, jobs::RunResult::Ok(ref o) if o.records == 0), "{r:?}");

        // zóny z nastavení Garminu: běžecký profil, podruhé beze změny
        // vážení: okno se nahradí, podruhé stejný počet
        for _ in 0..2 {
            let r = jobs::run_job(&rt, SOURCE, "vaha").await;
            assert!(matches!(r, jobs::RunResult::Ok(ref o) if o.records == 1), "{r:?}");
        }
        assert_eq!(rt.store.read(&WEIGHT).unwrap().unwrap().height(), 1);

        let r = jobs::run_job(&rt, SOURCE, "zony").await;
        assert!(matches!(r, jobs::RunResult::Ok(ref o) if o.records == 1), "{r:?}");
        let g = peaka_core::zones::list_garmin(&rt).unwrap();
        assert_eq!((g[0].1.from, g[0].1.max), ([110.0, 130.0, 144.0, 154.0, 160.0], Some(186.0)));
        assert_eq!(g[0].1.note, "Garmin RUNNING, LACTATE_THRESHOLD");
        let r = jobs::run_job(&rt, SOURCE, "zony").await;
        assert!(matches!(r, jobs::RunResult::Ok(ref o) if o.records == 0), "{r:?}");

        // kalendář: okno se nahradí celé, odebraný trénink zmizí; starší řádky mimo okno zůstanou
        let old = df!("athlete_id" => [DEFAULT_ATHLETE], "workout_id" => ["garmin-cal:1"], "target" => [WATCH_TARGET],
            "date" => ["2020-01-01"], "state" => ["scheduled"]).unwrap();
        rt.store.upsert(&WORKOUT_STATUS, old).unwrap();
        let r = jobs::run_job(&rt, SOURCE, "kalendar").await;
        assert!(matches!(r, jobs::RunResult::Ok(ref o) if o.records == 2), "{r:?}");
        let r = jobs::run_job(&rt, SOURCE, "kalendar").await;
        assert!(matches!(r, jobs::RunResult::Ok(ref o) if o.records == 1), "{r:?}");
        let ws = rt.store.read(&WORKOUT_STATUS).unwrap().unwrap();
        assert_eq!(col_str(&ws, "workout_id"), ["garmin-cal:1", "garmin-cal:501"]);
        assert_eq!(col_str(&ws, "name")[1], "Syntetické intervaly");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[tokio::test]
    async fn spatny_klic_skonci_chybou_v_job_runs() {
        let d = tmp("badkey");
        let rt = runtime(&d, fake_bridge().await, "jjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjj");
        let r = jobs::run_job(&rt, SOURCE, "aktivity").await;
        assert!(matches!(r, jobs::RunResult::Failed(ref e) if e.contains("401")), "{r:?}");
        let runs = jobs::recent_runs(&rt, 5).unwrap().unwrap();
        assert_eq!(peaka_core::web::col_str(&runs, "result"), ["chyba"]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[tokio::test]
    async fn selhavajici_detail_jde_na_konec_fronty() {
        let d = tmp("fails");
        let rt = runtime(&d, fake_bridge().await, KEY);
        // falešný most: detail aktivit s id končícím 3 selže; 13 je nejnovější
        let acts = df!("id" => ["g:13", "g:14", "g:15"], "athlete_id" => [DEFAULT_ATHLETE; 3], "source" => [SOURCE; 3],
            "external_id" => ["13", "14", "15"], "date" => ["2026-03-03", "2026-03-02", "2026-03-01"],
            "start" => ["2026-03-03 07:00:00", "2026-03-02 07:00:00", "2026-03-01 07:00:00"]).unwrap();
        rt.store.upsert(&ACTIVITIES, acts).unwrap();
        let fails = Fails::default();
        let sc = || client(&reqwest::Client::new(), &rt.config(SOURCE));
        let o = sync_details(rt.clone(), sc(), StdDuration::ZERO, fails.clone()).await.unwrap();
        assert!(o.message.starts_with("detaily aktivit: 2, chyb: 1, zbývá: 1"), "{}", o.message);
        for _ in 0..2 {
            assert!(sync_details(rt.clone(), sc(), StdDuration::ZERO, fails.clone()).await.is_err(), "zbývá jen selhávající");
        }
        // nová aktivita přijde na řadu dřív než selhávající, i když je starší
        let older = df!("id" => ["g:10"], "athlete_id" => [DEFAULT_ATHLETE], "source" => [SOURCE], "external_id" => ["10"],
            "date" => ["2026-02-01"], "start" => ["2026-02-01 07:00:00"]).unwrap();
        rt.store.upsert(&ACTIVITIES, older).unwrap();
        let o = sync_details(rt.clone(), sc(), StdDuration::ZERO, fails.clone()).await.unwrap();
        assert!(rt.store.has_stream("g:10"));
        assert!(o.message.contains("opakovaně selhává: 1"), "{}", o.message);
        // počasí (#329): °F → °C, mph → km/h, poloha se neukládá
        let w = rt.store.read(&ACTIVITY_WEATHER).unwrap().unwrap();
        let i = col_str(&w, "activity_id").iter().position(|x| x == "g:10").unwrap();
        assert_eq!((col_f64(&w, "temp_c")[i], col_f64(&w, "feels_c")[i], col_f64(&w, "wind_kmh")[i]), (Some(20.0), Some(21.1), Some(8.0)));
        assert_eq!(col_str(&w, "conditions")[i], "Fair");
        assert!(w.column("latitude").is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[tokio::test]
    async fn po_importu_hned_detaily() {
        let d = tmp("event");
        let rt = runtime(&d, fake_bridge().await, KEY);
        jobs::start(&rt);
        let r = jobs::run_job(&rt, SOURCE, "aktivity").await;
        assert!(matches!(r, jobs::RunResult::Ok(_)), "{r:?}");
        let id = col_str(&rt.store.read(&ACTIVITIES).unwrap().unwrap(), "id")[0].clone();
        for _ in 0..200 {
            if rt.store.has_stream(&id) {
                break;
            }
            tokio::time::sleep(StdDuration::from_millis(20)).await;
        }
        assert!(rt.store.has_stream(&id), "detaily se stáhly hned po importu");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn kalendar_defenzivne() {
        let v = json!({"workoutScheduleList": [
            {"workoutScheduleId": 1, "date": "2026-03-02", "workoutName": "A", "sportTypeKey": "running"},
            {"id": 2, "itemType": "workout", "calendarDate": "2026-03-03T00:00:00", "title": "B", "workout": {"workoutId": 9}},
            {"id": 3, "itemType": "activity", "date": "2026-03-03"},
            {"id": 4, "date": "nevim"},
            {"date": "2026-03-04"}
        ]});
        let items = scheduled(&v);
        assert_eq!(items.len(), 2);
        assert_eq!(items[1], client::Scheduled { schedule_id: "2".into(), workout_id: Some("9".into()), date: "2026-03-03".into(), name: Some("B".into()), sport: None });
        assert!(scheduled(&json!(null)).is_empty());
        assert!(scheduled(&json!({"x": 1})).is_empty());
    }

    #[test]
    fn predikce_z_odpovedi() {
        let today = NaiveDate::from_ymd_opt(2026, 3, 5).unwrap();
        let (day, v) = client::predictions(&json!({"time5K": 1500.0, "time10K": -1}), today).unwrap();
        assert_eq!((day.as_str(), v), ("2026-03-05", vec![("pred_5k", 1500.0)]));
        let arr = json!([{"calendarDate": "2026-03-02", "time5K": 1510.0}, {"calendarDate": "2026-03-04", "time5K": 1495.0}]);
        assert_eq!(client::predictions(&arr, today).unwrap(), ("2026-03-04".into(), vec![("pred_5k", 1495.0)]));
        assert!(client::predictions(&json!(null), today).is_none());
        assert!(client::predictions(&json!({"time5K": 0}), today).is_none());
        // zóny: bez běžeckého profilu výchozí, nestoupající hranice = nic
        let def = json!([{"sport": "DEFAULT", "zone1Floor": 100, "zone2Floor": 120, "zone3Floor": 135, "zone4Floor": 150, "zone5Floor": 160, "maxHeartRateUsed": 150}]);
        assert_eq!(client::hr_zones(&def).unwrap(), ([100.0, 120.0, 135.0, 150.0, 160.0], None, "Garmin DEFAULT, ?".into()));
        assert!(client::hr_zones(&json!([{"sport": "RUNNING", "zone1Floor": 100, "zone2Floor": 90}])).is_none());
        assert!(client::hr_zones(&json!({"error": 1})).is_none());
        let a = activities_df(&[json!({"activityId": 1, "startTimeLocal": "2026-03-01 07:00:00", "vO2MaxValue": 52.0})]).unwrap();
        assert_eq!(peaka_core::web::col_f64(&a, "vo2max"), vec![Some(52.0)]);
        // sebehodnocení z hodinek (#325): nahoře i v summaryDTO, nesmysly = null
        let a = activities_df(&[
            json!({"activityId": 1, "startTimeLocal": "2026-03-01 07:00:00", "directWorkoutRpe": 50, "directWorkoutFeel": 75}),
            json!({"activityId": 2, "startTimeLocal": "2026-03-02 07:00:00", "summaryDTO": {"directWorkoutRpe": 70.0, "directWorkoutFeel": 25.0}}),
            json!({"activityId": 3, "startTimeLocal": "2026-03-03 07:00:00", "directWorkoutRpe": 500, "directWorkoutFeel": "?"}),
        ])
        .unwrap();
        assert_eq!(peaka_core::web::col_f64(&a, "garmin_rpe"), vec![Some(5.0), Some(7.0), None]);
        assert_eq!(peaka_core::web::col_f64(&a, "garmin_feel"), vec![Some(75.0), Some(25.0), None]);
    }

    /// Falešný most s kalendářem v paměti: zápisy tréninků, naplánování, push.
    async fn push_bridge() -> (String, Arc<Mutex<Vec<serde_json::Value>>>, Arc<std::sync::atomic::AtomicUsize>) {
        use axum::{extract::Path as P, routing::{post, put}};
        let cal: Arc<Mutex<Vec<serde_json::Value>>> = Arc::default();
        let pushes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let workouts: Arc<Mutex<HashMap<i64, serde_json::Value>>> = Arc::default();
        let (c1, c2, c3, w1, w2, w3, p1) = (cal.clone(), cal.clone(), cal.clone(), workouts.clone(), workouts.clone(), workouts.clone(), pushes.clone());
        let app = Router::new()
            .route("/calendar", get(move || { let c = c1.clone(); async move { Json(json!({"data": *c.lock().unwrap()})) } }))
            .route("/devices", get(|| async { Json(json!({"data": [{"deviceId": 42, "productDisplayName": "Syntetické hodinky"}]})) }))
            .route("/workouts", post(move |Json(b): Json<serde_json::Value>| { let w = w1.clone(); async move {
                assert_eq!(b["sportType"]["sportTypeKey"], "running");
                let mut w = w.lock().unwrap();
                let id = 900 + w.len() as i64;
                w.insert(id, b);
                Json(json!({"data": {"workoutId": id}}))
            } }))
            .route("/workouts/{id}", put(move |P(id): P<i64>, Json(b): Json<serde_json::Value>| { let (w, c) = (w2.clone(), c2.clone()); async move {
                w.lock().unwrap().insert(id, b.clone());
                for e in c.lock().unwrap().iter_mut().filter(|e| e["workout"]["workoutId"] == id) {
                    e["workout"]["description"] = b["description"].clone();
                }
                Json(json!({"data": {}}))
            } }))
            .route("/workouts/{id}/schedule", post(move |P(id): P<i64>, Json(b): Json<serde_json::Value>| { let (w, c) = (w3.clone(), c3.clone()); async move {
                let desc = w.lock().unwrap()[&id]["description"].clone();
                let mut c = c.lock().unwrap();
                let sid = 5000 + c.len() as i64;
                c.push(json!({"workoutScheduleId": sid, "calendarDate": b["date"], "workout": {"workoutId": id, "description": desc}}));
                Json(json!({"data": {"workoutScheduleId": sid}}))
            } }))
            .route("/workouts/{id}/push", post(move |Json(b): Json<serde_json::Value>| { let p = p1.clone(); async move {
                assert_eq!(b["deviceId"], 42);
                p.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                Json(json!({"data": {}}))
            } }));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        (format!("http://{addr}"), cal, pushes)
    }

    #[tokio::test]
    async fn odeslani_do_hodinek() {
        use polars::prelude::{col, lit, IntoLazy};
        use peaka_core::schema::{PLAN_ENTRIES, WORKOUTS};
        let dir = tmp("push");
        let (url, cal, pushes) = push_bridge().await;
        let rt = runtime(&dir, url, KEY);
        let d1 = (Local::now().date_naive() + Duration::days(2)).to_string();
        let d2 = (Local::now().date_naive() + Duration::days(3)).to_string();
        let today = Local::now().date_naive().to_string();
        let plan = df!("id" => ["sheet:a", "sheet:b", "sheet:c"], "athlete_id" => [1i64; 3], "source" => ["sheet"; 3],
            "external_id" => [d1.as_str(), d2.as_str(), today.as_str()], "date" => [d1.as_str(), d2.as_str(), today.as_str()],
            "text" => ["Volný běh 10km", "Fartlek nejasný", "Volný běh 5km"], "status" => ["planned"; 3]).unwrap();
        rt.store.upsert(&PLAN_ENTRIES, plan).unwrap();
        let steps = r#"[{"kind":"interval","end":"distance","meters":10000.0,"note":"Z2"}]"#;
        let wo = |h: &str| df!("id" => ["plan-parser:sheet:a", "plan-parser:sheet:b", "plan-parser:sheet:c"], "athlete_id" => [1i64; 3],
            "source" => ["plan-parser"; 3], "plan_entry_id" => ["sheet:a", "sheet:b", "sheet:c"], "name" => ["Volný běh 10 km", "", "Volný běh 5 km"],
            "steps_json" => [steps, "[]", steps], "status" => ["ok", "review", "ok"], "reason" => ["", "nerozumím", ""], "plan_hash" => [h, "x", "y"]).unwrap();
        rt.store.upsert(&WORKOUTS, wo("h1")).unwrap();
        let sc = || client(&reqwest::Client::new(), &rt.config(SOURCE));

        // nasucho: nic se nezapíše, jen stav pending
        let o = sync_push(rt.clone(), sc(), "nasucho".into(), None).await.unwrap();
        assert!(o.message.starts_with("nasucho: vytvořit 1, přepsat 0") && o.message.contains("ke kontrole 1"), "{}", o.message);
        assert!(cal.lock().unwrap().is_empty());
        let ws = rt.store.read(&WORKOUT_STATUS).unwrap().unwrap();
        assert_eq!(col_str(&ws, "state"), ["pending"]);
        assert_eq!(col_str(&ws, "error"), ["nasucho: vytvořit"]);

        // zápis: vytvoří, naplánuje, pošle do hodinek (jediné zařízení z /devices); dnešek se nemění
        let o = sync_push(rt.clone(), sc(), "zapisovat".into(), None).await.unwrap();
        assert_eq!(o.records, 1, "{}", o.message);
        {
            let c = cal.lock().unwrap();
            assert_eq!(c.len(), 1);
            assert_eq!(c[0]["calendarDate"], d1.as_str());
            let desc = c[0]["workout"]["description"].as_str().unwrap();
            assert!(desc.starts_with("Volný běh 10km\n\n#r ") && desc.ends_with(&d1), "{desc}");
        }
        assert_eq!(pushes.load(std::sync::atomic::Ordering::Relaxed), 1);
        let ws = rt.store.read(&WORKOUT_STATUS).unwrap().unwrap().lazy().filter(col("workout_id").eq(lit("plan-parser:sheet:a"))).collect().unwrap();
        assert_eq!((col_str(&ws, "state"), col_str(&ws, "external_id")), (vec!["sent".to_string()], vec!["900".to_string()]));

        // podruhé beze změny, po změně plánu přepsat (žádný nový trénink)
        let o = sync_push(rt.clone(), sc(), "zapisovat".into(), None).await.unwrap();
        assert!(o.message.contains("beze změny 1"), "{}", o.message);
        rt.store.upsert(&WORKOUTS, wo("h2")).unwrap();
        let o = sync_push(rt.clone(), sc(), "zapisovat".into(), Some(42)).await.unwrap();
        assert!(o.message.starts_with("vytvořit 0, přepsat 1"), "{}", o.message);
        assert_eq!(cal.lock().unwrap().len(), 1);
        assert_eq!(sync_push(rt.clone(), sc(), "vypnuto".into(), None).await.unwrap().records, 0);
        assert!(sync_push(rt.clone(), sc(), "cokoli".into(), None).await.is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn vazeni_z_garminu() {
        // 2026-03-02 06:45 jako místní čas v ms
        let ms = 1_772_433_900_000i64;
        let v = json!({"dailyWeightSummaries": [
            {"summaryDate": "2026-03-02", "allWeightMetrics": [
                {"samplePk": 11, "date": ms, "calendarDate": "2026-03-02", "weight": 76543.0, "sourceType": "INDEX_SCALE"},
                {"samplePk": 12, "calendarDate": "2026-03-02", "weight": null}]},
            {"summaryDate": "2026-03-01", "allWeightMetrics": [], "latestWeight": {"samplePk": 10, "calendarDate": "2026-03-01", "weight": 77.0, "sourceType": "MANUAL"}},
            {"summaryDate": "2026-02-28", "allWeightMetrics": [{"samplePk": 9, "calendarDate": "2026-02-28", "weight": 900000.0}]}]});
        let df = client::weigh_ins(&v).unwrap();
        assert_eq!(col_f64(&df, "weight_kg"), [Some(76.5), Some(77.0)], "bez váhy a nesmysl se přeskočí");
        assert_eq!(col_str(&df, "time"), ["06:45", ""]);
        assert_eq!(col_str(&df, "origin"), ["INDEX_SCALE", "MANUAL"]);
        assert_eq!(client::weigh_ins(&json!(null)).unwrap().height(), 0);
    }

    #[test]
    fn dalsi_denni_metriky() {
        let sleep = json!({"dailySleepDTO": {"deepSleepSeconds": 5400, "remSleepSeconds": 6000, "averageRespirationValue": 14.2, "averageSpO2Value": -1}});
        let sum = json!({"totalSteps": 12000, "averageStressLevel": -1, "vigorousIntensityMinutes": 30,
            "totalKilocalories": 2850.0, "activeKilocalories": 980.0, "bmrKilocalories": 1870.0,
            "restStressDuration": 30000, "lowStressDuration": 20000, "activityStressDuration": 9000, "uncategorizedStressDuration": 21000, "highStressDuration": -1});
        let ts = json!({"mostRecentVO2Max": {"generic": {"vo2MaxPreciseValue": 51.3}},
            "mostRecentTrainingStatus": {"latestTrainingStatusData": {"1": {"acuteTrainingLoadDTO": {"dailyTrainingLoadAcute": 100}},
                "2": {"primaryTrainingDevice": true, "trainingStatusFeedbackPhrase": "PRODUCTIVE_1", "acuteTrainingLoadDTO": {"dailyTrainingLoadAcute": 480, "dailyTrainingLoadChronic": 500}}}},
            "mostRecentTrainingLoadBalance": {"metricsTrainingLoadBalanceDTOMap": {"2": {"monthlyLoadAnaerobic": 120, "monthlyLoadAnaerobicTargetMin": 100}}}});
        let x: std::collections::HashMap<_, _> = client::day_extras(&sleep, &sum, &ts).into_iter().collect();
        assert_eq!((x["sleep_deep_s"], x["resp_sleep"], x["spo2_sleep"]), (Some(5400.0), Some(14.2), None), "-1 = chybí");
        assert_eq!((x["steps"], x["stress_avg"], x["im_vigorous"]), (Some(12000.0), None, Some(30.0)));
        assert_eq!((x["kcal_total"], x["kcal_active"], x["kcal_bmr"], x["worn_s"]), (Some(2850.0), Some(980.0), Some(1870.0), Some(80000.0)), "kalorie a nošení (#341)");
        assert_eq!((x["load_acute"], x["load_chronic"], x["load_anaer"], x["vo2max"]), (Some(480.0), Some(500.0), Some(120.0), Some(51.3)), "primární zařízení");
        let s = client::training_status_summary(&ts).unwrap();
        assert_eq!((s["status_phrase"].as_str(), s["targets"]["anaer"][0].as_f64()), (Some("PRODUCTIVE_1"), Some(100.0)));
        assert!(client::training_status_summary(&json!(null)).is_none());
        assert_eq!(client::overall_score(&json!({"overallScore": 6400}), "enduranceScoreDTO"), Some(6400.0));
        assert_eq!(client::overall_score(&json!([{"hillScoreDTO": {"overallScore": 61}}]), "hillScoreDTO"), Some(61.0));
        assert_eq!(client::overall_score(&json!({"overallScore": 0}), "x"), None);
        assert!(client::day_extras(&json!(null), &json!(null), &json!(null)).iter().all(|(_, v)| v.is_none()));
    }

    #[test]
    fn profil_z_garminu() {
        let v = json!({"userData": {"gender": "FEMALE", "birthDate": "1990-02-03", "height": 168.0, "weight": 61500.0,
            "vo2MaxRunning": 48.0, "lactateThresholdHeartRate": 170, "lactateThresholdSpeed": 0.3333, "measurementSystem": "metric"}});
        let p = client::athlete_profile(&v);
        let get = |k: &str| p.iter().find(|(f, _)| *f == k).map(|(_, v)| v.clone());
        assert_eq!(get("gender"), Some(json!("female")));
        assert_eq!(get("weight_kg"), Some(json!(61.5)));
        assert_eq!(get("lt_pace_s"), Some(json!(300.0)), "3,333 m/s = 5:00/km");
        assert_eq!(get("birth_date"), Some(json!("1990-02-03")));
        assert!(client::athlete_profile(&json!({"userData": {"gender": null, "weight": 0}})).is_empty());
    }

    #[test]
    fn zavody_z_garminu() {
        let v = json!([
            {"id": 1, "eventName": "Půlmaraton", "date": "2027-04-04", "race": true, "location": "Praha",
             "completionTarget": {"value": 21.0975, "unit": "kilometer", "unitType": "distance"},
             "eventCustomization": {"customGoal": {"value": 6300.0, "unit": "second", "unitType": "time"}, "isPrimaryEvent": true}},
            {"id": 2, "eventName": "Cíl: 1000 km", "date": "2027-12-31", "race": false},
            // závod z katalogu (Ahotu) má v Garminu race: false (#258)
            {"id": 6, "eventName": "Noční desítka", "date": "2026-09-05", "race": false, "eventType": "running", "provider": "ahotu",
             "eventRef": "1-2", "completionTarget": {"value": 10000.0, "unit": "meter", "unitType": "distance"},
             "eventCustomization": {"customGoal": {"value": 3000.0, "unit": "second", "unitType": "time"}, "isPrimaryEvent": false}},
            // vlastní běžecká událost bez katalogu: rozhoduje sport a vzdálenost
            {"id": 7, "eventName": "Vlastní závod", "date": "2026-10-10", "race": false, "eventType": "running",
             "completionTarget": {"value": 5, "unit": "kilometer", "unitType": "distance"}},
            {"id": 8, "eventName": "Roční cíl", "date": "2026-12-31", "race": false, "eventType": "running",
             "completionTarget": {"value": 1000, "unit": "kilometer", "unitType": "distance"}},
            {"id": "3", "title": "Míle", "date": "2027-06-01T09:00:00", "completionTarget": {"value": 1, "unit": "mile"}},
            {"eventName": "bez id", "date": "2027-06-02"},
            {"id": 5, "eventName": "Divné datum", "date": "brzy"}
        ]);
        let e = client::race_events(&v);
        assert_eq!(e.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["1", "6", "7", "3"]);
        assert_eq!((e[1].distance_m, e[1].goal_time_s), (Some(10000.0), Some(3000.0)));
        let e: Vec<_> = e.into_iter().filter(|e| e.id == "1" || e.id == "3").collect();
        assert_eq!((e[0].distance_m, e[0].goal_time_s, e[0].primary, e[0].location.as_deref()), (Some(21097.5), Some(6300.0), true, Some("Praha")));
        assert_eq!((e[1].id.as_str(), e[1].date.as_str(), e[1].name.as_str(), e[1].distance_m), ("3", "2027-06-01", "Míle", Some(1609.344)));
    }

    #[tokio::test]
    async fn zavody_job() {
        use axum::routing::get;
        let app = Router::new().route(
            "/events",
            get(|Query(q): Query<HashMap<String, String>>| async move {
                let start = NaiveDate::parse_from_str(&q["start"], "%Y-%m-%d").unwrap();
                let end = NaiveDate::parse_from_str(&q["end"], "%Y-%m-%d").unwrap();
                assert!(end - start <= Duration::days(366), "most bere nejvýš 366 dní");
                let today = Local::now().date_naive();
                // minulý, budoucí, starší než rok (historie od sync_from) a cíl, který není závod
                let all = [(1, today - Duration::days(30), true), (2, today + Duration::days(30), true), (3, today - Duration::days(500), true), (4, today - Duration::days(10), false)];
                let data: Vec<_> = all
                    .iter()
                    .filter(|(_, d, _)| *d >= start && *d <= end)
                    .map(|(id, d, race)| json!({"id": id, "eventName": if *race { "Syntetický závod" } else { "Cíl" }, "date": d.to_string(), "race": race,
                        "completionTarget": {"value": 10, "unit": "kilometer"}}))
                    .collect();
                Json(json!({"data": data}))
            }),
        );
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let dir = tmp("zavody");
        let rt = runtime(&dir, format!("http://{addr}"), KEY);
        // starý závod z Garminu, který už v Garminu není, zmizí; ruční zůstane
        let old = df!("id" => ["garmin-bridge:9", "manual:m"], "athlete_id" => [1i64; 2], "source" => [SOURCE, "manual"],
            "date" => [(Local::now().date_naive() + Duration::days(5)).to_string(), "2027-01-01".to_string()], "name" => ["Zrušený", "Ruční"]).unwrap();
        rt.store.upsert(&RACES, old).unwrap();
        let o = sync_races(rt.clone(), client(&reqwest::Client::new(), &rt.config(SOURCE))).await.unwrap();
        // i závod starší než rok (sync_from 2025-01-01), cíl se jen spočítá jako přeskočený
        assert_eq!(o.records, 3, "{}", o.message);
        assert!(o.message.contains("nejbližší") && o.message.contains("přeskočeno 1"), "{}", o.message);
        let r = rt.store.read(&RACES).unwrap().unwrap();
        let mut names = col_str(&r, "name");
        names.sort();
        assert_eq!(names, ["Ruční", "Syntetický závod", "Syntetický závod", "Syntetický závod"]);
        assert_eq!(col_f64(&r, "distance_m").iter().flatten().copied().collect::<Vec<_>>(), [10000.0; 3]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
