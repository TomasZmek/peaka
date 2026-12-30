//! Souhrn dat pro AI rozbor (#249).
//!
//! Model nikdy nedostane surová data. Dostane jen tento souhrn: čísla za posledních 6 týdnů, bez
//! jména, polohy, názvů aktivit, poznámek a názvu závodu. Stejný JSON se ukáže uživateli v náhledu
//! („co se posílá“), takže je přesně vidět, co opustí Peaku.
use chrono::{Datelike, Duration, NaiveDate};
use peaka_core::{
    runtime::Runtime,
    schema::{ACTIVITIES, ACTIVITY_FEEL, HEALTH_DAILY, PLAN_ENTRIES, PROFILE, WELLNESS},
    web::{col_f64, col_str},
};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};

/// Kolik týdnů souhrn pokrývá.
pub const WEEKS: i64 = 6;
/// Nejdelší text položky plánu, který se pošle.
const PLAN_TEXT_MAX: usize = 160;

#[derive(Debug, Default, Serialize, PartialEq)]
pub struct Summary {
    /// Den, ke kterému je souhrn (dnešek).
    pub date: String,
    pub weeks: i64,
    pub athlete: Athlete,
    /// Týdny od nejstaršího, začínají pondělím.
    pub weekly: Vec<Week>,
    pub load: Option<Load>,
    pub recovery: Recovery,
    /// Ranní check-in a RPE z aktivit (bez poznámek).
    pub wellbeing: Option<Wellbeing>,
    pub plan: Plan,
    /// Nejbližší závod do 16 týdnů (bez názvu).
    pub race: Option<Race>,
}

#[derive(Debug, Default, Serialize, PartialEq)]
pub struct Athlete {
    pub age: Option<i32>,
    pub sex: Option<String>,
    pub weight_kg: Option<f64>,
    pub vo2max: Option<f64>,
    pub max_hr: Option<f64>,
    pub resting_hr: Option<f64>,
    pub lt_hr: Option<f64>,
    /// Tempo na laktátovém prahu `m:ss` /km.
    pub lt_pace: Option<String>,
}

#[derive(Debug, Default, Serialize, PartialEq)]
pub struct Week {
    pub start: String,
    pub run_km: f64,
    pub runs: usize,
    pub longest_run_km: f64,
    /// Čas všech aktivit (běh i ostatní sporty) v hodinách.
    pub hours: f64,
    /// Z toho jiné sporty než běh (h).
    pub other_hours: f64,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Load {
    /// Poměr akutní a chronické zátěže.
    pub acwr: f64,
    /// `garmin` (zátěž z Garminu) nebo `km` (7 dní proti průměru 4 týdnů).
    pub source: &'static str,
    /// Stav tréninku z Garminu (např. `PRODUCTIVE`), když je.
    pub training_status: Option<String>,
}

#[derive(Debug, Default, Serialize, PartialEq)]
pub struct Recovery {
    pub hrv_7d: Option<f64>,
    pub hrv_28d: Option<f64>,
    pub rhr_7d: Option<f64>,
    pub rhr_28d: Option<f64>,
    pub sleep_h_7d: Option<f64>,
    pub sleep_score_7d: Option<f64>,
    pub stress_7d: Option<f64>,
    pub readiness_7d: Option<f64>,
    /// Posledních 7 dní po dnech.
    pub days: Vec<Day>,
}

#[derive(Debug, Default, Serialize, PartialEq)]
pub struct Day {
    pub date: String,
    pub hrv: Option<f64>,
    pub rhr: Option<f64>,
    pub sleep_h: Option<f64>,
    pub readiness: Option<f64>,
}

#[derive(Debug, Default, Serialize, PartialEq)]
pub struct Wellbeing {
    /// Ranní check-in za posledních 7 dní, stupnice 1–5 (5 = nejlepší).
    pub days: Vec<Checkin>,
    pub sick_days_14d: usize,
    /// Průměrné RPE (1–10) z aktivit za 14 dní.
    pub rpe_avg_14d: Option<f64>,
}

#[derive(Debug, Default, Serialize, PartialEq)]
pub struct Checkin {
    pub date: String,
    pub energy: Option<f64>,
    pub muscles: Option<f64>,
    pub mood: Option<f64>,
    pub sleep: Option<f64>,
    pub stress: Option<f64>,
    pub sick: bool,
}

#[derive(Debug, Default, Serialize, PartialEq)]
pub struct Plan {
    pub done_14d: usize,
    pub skipped_14d: usize,
    pub missed_14d: usize,
    /// Plán na příštích 7 dní (text zkrácený na 160 znaků).
    pub next: Vec<PlanDay>,
}

#[derive(Debug, Default, Serialize, PartialEq)]
pub struct PlanDay {
    pub date: String,
    pub text: String,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Race {
    pub days: i64,
    pub distance_km: Option<f64>,
    pub goal_time: Option<String>,
    pub goal_pace: Option<String>,
}

fn date(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s.get(..10)?, "%Y-%m-%d").ok()
}

fn r1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn clock(s: f64) -> String {
    let s = s.round() as i64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

fn avg(v: impl Iterator<Item = f64>) -> Option<f64> {
    let v: Vec<f64> = v.collect();
    (!v.is_empty()).then(|| r1(v.iter().sum::<f64>() / v.len() as f64))
}

fn is_run(ty: &str) -> bool {
    ty.contains("running")
}

/// Text plánu bez řídicích znaků, zkrácený na celé znaky.
fn clean_text(s: &str) -> String {
    let t: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.chars().count() > PLAN_TEXT_MAX {
        t.chars().take(PLAN_TEXT_MAX - 1).collect::<String>() + "…"
    } else {
        t
    }
}

/// Spočítá souhrn k dnešku `today`.
pub fn build(rt: &Runtime, today: NaiveDate) -> anyhow::Result<Summary> {
    let mut s = Summary { date: today.to_string(), weeks: WEEKS, ..Default::default() };

    // profil
    if let Ok(p) = peaka_core::athlete::resolve_at(rt, today) {
        s.athlete = Athlete {
            age: p.age,
            sex: p.text("gender").map(str::to_string),
            weight_kg: p.num("weight_kg").map(r1),
            vo2max: p.num("vo2max").map(r1),
            max_hr: p.num("max_hr"),
            resting_hr: p.num("resting_hr").map(r1),
            lt_hr: p.num("lt_hr"),
            lt_pace: p.num("lt_pace_s").map(clock),
        };
    }

    // týdny
    let first = today - Duration::days(today.weekday().num_days_from_monday() as i64) - Duration::weeks(WEEKS - 1);
    s.weekly = (0..WEEKS).map(|w| Week { start: (first + Duration::weeks(w)).to_string(), ..Default::default() }).collect();
    let mut run_days: Vec<(NaiveDate, f64)> = vec![];
    let mut act_ids: HashMap<String, NaiveDate> = HashMap::new();
    if let Some(df) = rt.store.read(&ACTIVITIES)? {
        let (id, d, ty, dist, dur) = (col_str(&df, "id"), col_str(&df, "date"), col_str(&df, "type"), col_f64(&df, "distance_m"), col_f64(&df, "duration_s"));
        for i in 0..df.height() {
            let Some(day) = date(&d[i]) else { continue };
            act_ids.insert(id[i].clone(), day);
            let km = dist[i].unwrap_or(0.0) / 1000.0;
            if is_run(&ty[i]) {
                run_days.push((day, km));
            }
            if day < first || day > today {
                continue;
            }
            let w = &mut s.weekly[((day - first).num_days() / 7) as usize];
            let h = dur[i].unwrap_or(0.0) / 3600.0;
            w.hours += h;
            if is_run(&ty[i]) {
                w.run_km += km;
                w.runs += 1;
                w.longest_run_km = w.longest_run_km.max(km);
            } else {
                w.other_hours += h;
            }
        }
    }
    for w in &mut s.weekly {
        (w.run_km, w.longest_run_km, w.hours, w.other_hours) = (r1(w.run_km), r1(w.longest_run_km), r1(w.hours), r1(w.other_hours));
    }

    // zdraví po dnech (poslední hodnota dne)
    let mut health: BTreeMap<NaiveDate, [Option<f64>; 8]> = BTreeMap::new();
    if let Some(df) = rt.store.read(&HEALTH_DAILY)? {
        let d = col_str(&df, "date");
        let cols = ["hrv_avg", "rhr", "sleep_s", "sleep_score", "stress_avg", "readiness", "load_acute", "load_chronic"].map(|c| col_f64(&df, c));
        for (i, day) in d.iter().enumerate() {
            let Some(day) = date(day) else { continue };
            let e = health.entry(day).or_default();
            for (j, c) in cols.iter().enumerate() {
                if let Some(v) = c.get(i).copied().flatten().filter(|v| v.is_finite()) {
                    e[j] = Some(v);
                }
            }
        }
    }
    let range = |from: i64, to: i64, j: usize| health.range(today - Duration::days(from - 1)..=today - Duration::days(to)).filter_map(move |(_, e)| e[j]);
    s.recovery = Recovery {
        hrv_7d: avg(range(7, 0, 0)),
        hrv_28d: avg(range(35, 7, 0)),
        rhr_7d: avg(range(7, 0, 1)),
        rhr_28d: avg(range(35, 7, 1)),
        sleep_h_7d: avg(range(7, 0, 2).map(|v| v / 3600.0)),
        sleep_score_7d: avg(range(7, 0, 3)),
        stress_7d: avg(range(7, 0, 4)),
        readiness_7d: avg(range(7, 0, 5)),
        days: (0..7)
            .rev()
            .map(|i| today - Duration::days(i))
            .filter_map(|d| {
                let e = health.get(&d)?;
                Some(Day { date: d.to_string(), hrv: e[0], rhr: e[1], sleep_h: e[2].map(|v| r1(v / 3600.0)), readiness: e[5] })
            })
            .collect(),
    };

    // zátěž: Garmin, jinak km
    let garmin = health.range(today - Duration::days(6)..=today).rev().find_map(|(_, e)| Some(e[6]? / e[7].filter(|c| *c > 0.0)?));
    let km = |from: i64| -> f64 { run_days.iter().filter(|(d, _)| *d > today - Duration::days(from) && *d <= today).map(|r| r.1).sum() };
    let chronic = km(28) / 4.0;
    let acwr = garmin.map(|a| (a, "garmin")).or_else(|| (chronic > 0.0).then(|| (km(7) / chronic, "km")));
    let status = latest_profile_json(rt, "garmin.training_status").and_then(|v| v.get("status").and_then(|s| s.as_str()).map(str::to_string));
    s.load = acwr.map(|(a, source)| Load { acwr: (a * 100.0).round() / 100.0, source, training_status: status });

    // subjektivní stav
    let mut wb = Wellbeing::default();
    if let Some(df) = rt.store.read(&WELLNESS)? {
        let d = col_str(&df, "date");
        let [en, mu, mo, sl, st] = ["energy", "muscles", "mood", "sleep", "stress"].map(|c| col_f64(&df, c));
        let sick = df.column("sick").ok().and_then(|c| c.i64().ok().map(|c| c.into_iter().collect::<Vec<_>>())).unwrap_or_default();
        let mut rows: Vec<Checkin> = vec![];
        for i in 0..df.height() {
            let Some(day) = date(&d[i]) else { continue };
            let is_sick = sick.get(i).copied().flatten().unwrap_or(0) == 1;
            if day > today - Duration::days(14) && day <= today && is_sick {
                wb.sick_days_14d += 1;
            }
            if day > today - Duration::days(7) && day <= today {
                rows.push(Checkin { date: day.to_string(), energy: en[i], muscles: mu[i], mood: mo[i], sleep: sl[i], stress: st[i], sick: is_sick });
            }
        }
        rows.sort_by(|a, b| a.date.cmp(&b.date));
        rows.dedup_by(|a, b| a.date == b.date);
        wb.days = rows;
    }
    if let Some(df) = rt.store.read(&ACTIVITY_FEEL)? {
        let (aid, rpe) = (col_str(&df, "activity_id"), col_f64(&df, "rpe"));
        wb.rpe_avg_14d = avg((0..df.height()).filter(|i| act_ids.get(&aid[*i]).is_some_and(|d| *d > today - Duration::days(14) && *d <= today)).filter_map(|i| rpe[i]));
    }
    if !wb.days.is_empty() || wb.rpe_avg_14d.is_some() || wb.sick_days_14d > 0 {
        s.wellbeing = Some(wb);
    }

    // plán
    if let Some(df) = rt.store.read(&PLAN_ENTRIES)? {
        let (d, text, st, aid) = (col_str(&df, "date"), col_str(&df, "text"), col_str(&df, "status"), col_str(&df, "activity_id"));
        for i in 0..df.height() {
            let Some(day) = date(&d[i]) else { continue };
            if day >= today - Duration::days(14) && day < today {
                match (st[i].as_str(), aid[i].is_empty()) {
                    ("skipped", _) => s.plan.skipped_14d += 1,
                    ("done", _) | (_, false) => s.plan.done_14d += 1,
                    _ => s.plan.missed_14d += 1,
                }
            } else if day >= today && day < today + Duration::days(7) && !text[i].trim().is_empty() {
                s.plan.next.push(PlanDay { date: day.to_string(), text: clean_text(&text[i]) });
            }
        }
        s.plan.next.sort_by(|a, b| a.date.cmp(&b.date));
    }

    // nejbližší závod (bez názvu a poznámky)
    if let Some(df) = peaka_core::calendar::races(rt)? {
        let (d, dist, goal) = (col_str(&df, "date"), col_f64(&df, "distance_m"), col_f64(&df, "goal_time_s"));
        s.race = (0..df.height())
            .filter_map(|i| Some((date(&d[i])?, dist[i].filter(|v| *v > 0.0), goal[i].filter(|v| *v > 0.0))))
            .filter(|(day, _, _)| *day >= today && *day <= today + Duration::weeks(16))
            .min_by_key(|r| r.0)
            .map(|(day, dist, goal)| Race {
                days: (day - today).num_days(),
                distance_km: dist.map(|m| (m / 100.0).round() / 10.0),
                goal_time: goal.map(clock),
                goal_pace: goal.zip(dist).map(|(g, m)| clock(g / (m / 1000.0))),
            });
    }
    Ok(s)
}

fn latest_profile_json(rt: &Runtime, key: &str) -> Option<serde_json::Value> {
    let df = rt.store.read(&PROFILE).ok()??;
    let (k, vf, v) = (col_str(&df, "key"), col_str(&df, "valid_from"), col_str(&df, "value_json"));
    let i = (0..df.height()).filter(|i| k[*i] == key).max_by(|a, b| vf[*a].cmp(&vf[*b]))?;
    serde_json::from_str(&v[i]).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use peaka_core::{schema::RACES, store::Store};
    use polars::prelude::*;
    use std::sync::Arc;

    #[test]
    fn souhrn_bez_osobnich_udaju() {
        let dir = std::env::temp_dir().join(format!("peaka-ai-summary-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let rt = Runtime::with_env(Store::open(&dir).unwrap(), vec![], Box::new(|_| None)).unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 3, 18).unwrap(); // středa
        rt.store
            .upsert(
                &ACTIVITIES,
                df!("id" => ["a", "b", "c", "x"], "athlete_id" => [1i64; 4], "source" => ["manual"; 4],
                    "date" => ["2026-03-16", "2026-03-17", "2026-03-14", "2026-01-01"],
                    "name" => ["Ranní běh v Stromovce", "Kolo", "Dlouhý běh", "starý"],
                    "type" => ["running", "cycling", "trail_running", "running"],
                    "distance_m" => [10000.0, 40000.0, 21000.0, 5000.0], "duration_s" => [3000.0, 5400.0, 7200.0, 1500.0])
                .unwrap(),
            )
            .unwrap();
        rt.store
            .upsert(&ACTIVITY_FEEL, df!("athlete_id" => [1i64, 1], "activity_id" => ["a", "c"], "rpe" => [4.0, 7.0], "feeling" => ["tajná poznámka", ""]).unwrap())
            .unwrap();
        rt.store
            .upsert(
                &HEALTH_DAILY,
                df!("athlete_id" => [1i64; 3], "source" => ["g"; 3], "date" => ["2026-03-18", "2026-03-17", "2026-03-01"],
                    "hrv_avg" => [Some(40.0), Some(44.0), Some(50.0)], "rhr" => [48.0, 50.0, 47.0], "sleep_s" => [Some(25200.0), Some(27000.0), None],
                    "load_acute" => [Some(600.0), None, None], "load_chronic" => [Some(500.0), None, None])
                .unwrap(),
            )
            .unwrap();
        rt.store
            .upsert(
                &WELLNESS,
                df!("athlete_id" => [1i64], "source" => ["manual"], "date" => ["2026-03-18"], "energy" => [2.0], "muscles" => [3.0],
                    "mood" => [4.0], "sleep" => [2.0], "stress" => [3.0], "sick" => [1i64], "note" => ["bolí mě v krku"])
                .unwrap(),
            )
            .unwrap();
        rt.store
            .upsert(
                &PLAN_ENTRIES,
                df!("id" => ["p1", "p2", "p3", "p4"], "athlete_id" => [1i64; 4], "source" => ["sheet"; 4],
                    "date" => ["2026-03-10", "2026-03-12", "2026-03-19", "2026-03-30"], "text" => ["volno", "intervaly", "6 × 1 km\\nv 4:30", "daleko"],
                    "status" => ["planned", "skipped", "planned", "planned"], "activity_id" => ["", "", "", ""])
                .unwrap(),
            )
            .unwrap();
        rt.store
            .upsert(
                &RACES,
                df!("id" => ["r"], "athlete_id" => [1i64], "source" => ["manual"], "date" => ["2026-04-12"], "name" => ["Pražský půlmaraton"],
                    "distance_m" => [21097.5], "goal_time_s" => [6300.0], "note" => ["Praha"])
                .unwrap(),
            )
            .unwrap();
        let s = build(&rt, today).unwrap();
        let _ = std::fs::remove_dir_all(&dir);

        assert_eq!(s.weekly.len(), 6);
        let last = s.weekly.last().unwrap();
        assert_eq!((last.start.as_str(), last.run_km, last.runs, last.other_hours), ("2026-03-16", 10.0, 1, 1.5));
        assert_eq!(s.weekly[4].longest_run_km, 21.0, "trail se počítá jako běh");
        let l = s.load.as_ref().unwrap();
        assert_eq!((l.acwr, l.source), (1.2, "garmin"));
        assert_eq!(s.recovery.hrv_7d, Some(42.0));
        assert_eq!(s.recovery.sleep_h_7d, Some(7.3));
        let wb = s.wellbeing.as_ref().unwrap();
        assert_eq!((wb.sick_days_14d, wb.rpe_avg_14d, wb.days.len()), (1, Some(5.5), 1));
        assert_eq!((s.plan.done_14d, s.plan.skipped_14d, s.plan.missed_14d), (0, 1, 1));
        assert_eq!(s.plan.next.len(), 1);
        let r = s.race.as_ref().unwrap();
        assert_eq!((r.days, r.distance_km, r.goal_time.as_deref(), r.goal_pace.as_deref()), (25, Some(21.1), Some("1:45:00"), Some("4:59")));

        // nic osobního: názvy aktivit, poznámky, název ani místo závodu
        let json = serde_json::to_string(&s).unwrap();
        for secret in ["Stromovce", "tajná", "krku", "Pražský", "Praha", "Dlouhý běh"] {
            assert!(!json.contains(secret), "{secret} nesmí do souhrnu");
        }
        let _ = Arc::new(());
    }

    #[test]
    fn zkraceni_textu() {
        assert_eq!(clean_text("a\nb\t c"), "a b c");
        let long = "x".repeat(300);
        assert_eq!(clean_text(&long).chars().count(), PLAN_TEXT_MAX);
        assert_eq!(clock(6300.0), "1:45:00");
        assert_eq!(clock(299.0), "4:59");
    }
}
