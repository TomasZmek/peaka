//! Váha jako jedna časová řada (#245).
//!
//! Zdroje: tabulka `weight` (vážení z Garminu a rychlý ruční zápis) a hmotnost z měření složení
//! těla (`body_composition`). Za den platí poslední vážení (podle času; měření složení těla bez
//! času je nejstarší). U každého bodu zůstává vidět zdroj. Hodnoty jsou osobní: nelogují se.
use crate::{
    runtime::Runtime,
    schema::{record_id, BODY_COMPOSITION, DEFAULT_ATHLETE, SOURCE_MANUAL, WEIGHT},
    web::{col_f64, col_str},
};
use anyhow::{bail, Result};
use chrono::{NaiveDate, NaiveTime};
use polars::prelude::*;
use serde::Serialize;
use std::collections::BTreeMap;

/// Zdroj bodu z měření složení těla.
pub const SOURCE_BODY: &str = "body";

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct WeighIn {
    pub id: String,
    pub date: String,
    /// `HH:MM`, prázdný = neznámý.
    pub time: String,
    pub kg: f64,
    /// `garmin-bridge`, `manual` nebo `body` (složení těla).
    pub source: String,
    /// Původ podle Garminu (např. `INDEX_SCALE`), jinak prázdný.
    pub origin: String,
}

/// Všechna vážení ze všech zdrojů, vzestupně podle data a času.
pub fn all(rt: &Runtime) -> Result<Vec<WeighIn>> {
    let mut out = vec![];
    if let Some(df) = rt.store.read(&WEIGHT)? {
        let (id, src, date, time, origin, kg) =
            (col_str(&df, "id"), col_str(&df, "source"), col_str(&df, "date"), col_str(&df, "time"), col_str(&df, "origin"), col_f64(&df, "weight_kg"));
        for i in 0..df.height() {
            let Some(kg) = kg[i].filter(|k| *k > 0.0) else { continue };
            out.push(WeighIn { id: id[i].clone(), date: date[i].clone(), time: time[i].clone(), kg, source: src[i].clone(), origin: origin[i].clone() });
        }
    }
    if let Some(df) = rt.store.read(&BODY_COMPOSITION)? {
        let (id, date, kg) = (col_str(&df, "id"), col_str(&df, "date"), col_f64(&df, "weight_kg"));
        for i in 0..df.height() {
            let Some(kg) = kg[i].filter(|k| *k > 0.0) else { continue };
            out.push(WeighIn { id: id[i].clone(), date: date[i].clone(), time: String::new(), kg, source: SOURCE_BODY.into(), origin: String::new() });
        }
    }
    out.sort_by(|a, b| (&a.date, &a.time).cmp(&(&b.date, &b.time)));
    Ok(out)
}

/// Denní řada: za každý den poslední vážení.
pub fn daily(all: &[WeighIn]) -> Vec<WeighIn> {
    let mut by_day: BTreeMap<&str, &WeighIn> = BTreeMap::new();
    for w in all {
        by_day.insert(&w.date, w);
    }
    by_day.into_values().cloned().collect()
}

/// Klouzavý průměr za `days` dní ke každému bodu denní řady (průměr bodů v okně, ne dnů).
pub fn rolling_avg(daily: &[WeighIn], days: i64) -> Vec<Option<f64>> {
    let parse = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok();
    daily
        .iter()
        .map(|w| {
            let d = parse(&w.date)?;
            let v: Vec<f64> = daily.iter().filter(|x| parse(&x.date).is_some_and(|x| x <= d && (d - x).num_days() < days)).map(|x| x.kg).collect();
            Some((v.iter().sum::<f64>() / v.len() as f64 * 10.0).round() / 10.0)
        })
        .collect()
}

/// Poslední vážení (pro profil sportovce a dlaždici na přehledu).
pub fn latest(rt: &Runtime) -> Result<Option<WeighIn>> {
    Ok(all(rt)?.pop())
}

/// Řádek rychlého ručního zápisu; id podle data a času, takže stejný zápis se nezdvojí.
pub fn manual_row(date: &str, time: &str, kg: f64) -> Result<DataFrame> {
    let Ok(d) = NaiveDate::parse_from_str(date.trim(), "%Y-%m-%d") else {
        bail!(crate::tr!("Datum vážení ve tvaru RRRR-MM-DD."));
    };
    let time = time.trim();
    // přesně HH:MM (chrono by vzalo i „7:5“)
    if !time.is_empty() && (time.len() != 5 || NaiveTime::parse_from_str(time, "%H:%M").is_err()) {
        bail!(crate::tr!("Čas vážení ve tvaru HH:MM."));
    }
    if !(25.0..=250.0).contains(&kg) {
        bail!(crate::tr!("Váha musí být mezi 25 a 250 kg."));
    }
    let id = record_id(SOURCE_MANUAL, &format!("weight:{d}T{time}"));
    Ok(df!(
        "id" => [id], "athlete_id" => [DEFAULT_ATHLETE], "source" => [SOURCE_MANUAL], "date" => [d.to_string()],
        "time" => [time], "weight_kg" => [(kg * 10.0).round() / 10.0], "origin" => [""]
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    fn w(date: &str, time: &str, kg: f64, source: &str) -> WeighIn {
        WeighIn { id: format!("{source}:{date}{time}"), date: date.into(), time: time.into(), kg, source: source.into(), origin: String::new() }
    }

    #[test]
    fn posledni_za_den_a_prumer() {
        let a = [w("2026-03-01", "", 80.0, "body"), w("2026-03-01", "07:10", 79.6, "garmin-bridge"), w("2026-03-03", "06:50", 79.0, "manual"), w("2026-03-12", "", 78.0, "body")];
        let d = daily(&a);
        assert_eq!(d.iter().map(|x| (x.kg, x.source.as_str())).collect::<Vec<_>>(), [(79.6, "garmin-bridge"), (79.0, "manual"), (78.0, "body")]);
        assert_eq!(rolling_avg(&d, 7), [Some(79.6), Some(79.3), Some(78.0)], "okno 7 dní");
    }

    #[test]
    fn rucni_zapis_a_slouceni() {
        assert!(manual_row("1.3.2026", "", 80.0).is_err());
        assert!(manual_row("2026-03-01", "7:5", 80.0).is_err());
        assert!(manual_row("2026-03-01", "", 300.0).is_err());
        let dir = std::env::temp_dir().join(format!("peaka-weight-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let rt = Runtime::new(Store::open(&dir).unwrap(), vec![]).unwrap();
        rt.store.upsert(&WEIGHT, manual_row("2026-03-02", "06:30", 79.84).unwrap()).unwrap();
        rt.store.upsert(&WEIGHT, manual_row("2026-03-02", "06:30", 79.84).unwrap()).unwrap();
        let body = df!("id" => ["body:2026-03-01"], "athlete_id" => [DEFAULT_ATHLETE], "source" => ["body"], "date" => ["2026-03-01"], "weight_kg" => [80.5]).unwrap();
        rt.store.upsert(&BODY_COMPOSITION, body).unwrap();
        let a = all(&rt).unwrap();
        assert_eq!(a.iter().map(|x| (x.kg, x.source.as_str())).collect::<Vec<_>>(), [(80.5, "body"), (79.8, "manual")], "stejný zápis se nezdvojí");
        assert_eq!(latest(&rt).unwrap().unwrap().kg, 79.8);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
