//! Rozbor závodu (#252): předpověď času z více zdrojů, srovnání s cílem, připravenost z tréninku,
//! doporučené tempo s mezičasy a po závodě přesnost předpovědí.
//!
//! Jen čte tabulky, nic nezapisuje. Výstup jsou čísla a kódy; texty skládá web (`t()`), aby šly
//! přeložit. Vzorce a pásma jsou popsané v `docs/TECHNICAL.md`.
use crate::{date, goal_pace, prep, race_result, sheet_pace_key, Race, Run, WEEKS};
use chrono::{Duration, NaiveDate};
use peaka_core::{
    runtime::Runtime,
    schema::{ACTIVITY_LAPS, HEALTH_DAILY, PLAN_ENTRIES, PROFILE},
    web::{col_f64, col_str},
};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};

/// Okno pro předpověď z vlastních výkonů (12 týdnů).
const PERF_DAYS: i64 = 84;

/// Skupina distance pro doporučená pásma.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    K5,
    K10,
    Half,
    Marathon,
}

impl Kind {
    pub fn of(distance_m: f64) -> Kind {
        match distance_m {
            d if d < 8000.0 => Kind::K5,
            d if d < 16000.0 => Kind::K10,
            d if d < 30000.0 => Kind::Half,
            _ => Kind::Marathon,
        }
    }
    fn idx(self) -> usize {
        self as usize
    }
}

// Doporučená pásma pro 8 týdnů před závodem (5 km, 10 km, půlmaraton, maraton).
const WEEKLY_KM: [(f64, f64); 4] = [(20.0, 40.0), (30.0, 50.0), (35.0, 65.0), (50.0, 90.0)];
const LONGEST_KM: [(f64, f64); 4] = [(8.0, 15.0), (12.0, 18.0), (18.0, 24.0), (30.0, 36.0)];
const LONG_RUNS: [f64; 4] = [2.0, 3.0, 4.0, 5.0];
const GOAL_PACE_KM: [f64; 4] = [8.0, 12.0, 20.0, 30.0];

/// Data pro výpočet, načtená z tabulek (v testech syntetická).
#[derive(Debug, Default)]
pub struct Inputs {
    pub runs: Vec<Run>,
    /// Úseky aktivit: id aktivity → (vzdálenost m, čas s) v pořadí.
    pub laps: HashMap<String, Vec<(f64, f64)>>,
    /// Historie profilu: klíč → [(platí od, hodnota JSON)] seřazené podle data.
    pub profile: BTreeMap<String, Vec<(String, String)>>,
    /// Zdraví po dnech: datum → (hrv, klidový tep, spánek s, akutní zátěž, chronická zátěž).
    pub health: BTreeMap<NaiveDate, [Option<f64>; 5]>,
    /// Plán: (datum, stav: done | skipped | open).
    pub plan: Vec<(NaiveDate, &'static str)>,
    pub vo2max: Option<f64>,
}

impl Inputs {
    pub fn load(rt: &Runtime, asof: NaiveDate) -> anyhow::Result<Inputs> {
        let mut inp = Inputs { runs: crate::runs(rt)?, ..Default::default() };
        if let Some(df) = rt.store.read(&ACTIVITY_LAPS)? {
            let (id, lap, dist, dur) = (col_str(&df, "activity_id"), col_f64(&df, "lap"), col_f64(&df, "distance_m"), col_f64(&df, "duration_s"));
            let mut tmp: HashMap<String, Vec<(f64, f64, f64)>> = HashMap::new();
            for i in 0..df.height() {
                if let (Some(d), Some(t)) = (dist[i].filter(|v| *v > 0.0), dur[i].filter(|v| *v > 0.0)) {
                    tmp.entry(id[i].clone()).or_default().push((lap[i].unwrap_or(0.0), d, t));
                }
            }
            inp.laps = tmp
                .into_iter()
                .map(|(k, mut v)| {
                    v.sort_by(|a, b| a.0.total_cmp(&b.0));
                    (k, v.into_iter().map(|(_, d, t)| (d, t)).collect())
                })
                .collect();
        }
        if let Some(df) = rt.store.read(&PROFILE)? {
            let (k, vf, v) = (col_str(&df, "key"), col_str(&df, "valid_from"), col_str(&df, "value_json"));
            for i in 0..df.height() {
                inp.profile.entry(k[i].clone()).or_default().push((vf[i].clone(), v[i].clone()));
            }
            for h in inp.profile.values_mut() {
                h.sort();
            }
        }
        if let Some(df) = rt.store.read(&HEALTH_DAILY)? {
            let d = col_str(&df, "date");
            let cols = ["hrv_avg", "rhr", "sleep_s", "load_acute", "load_chronic"].map(|c| col_f64(&df, c));
            for (i, day) in d.iter().enumerate() {
                let Some(day) = date(day) else { continue };
                let e = inp.health.entry(day).or_default();
                for (j, c) in cols.iter().enumerate() {
                    if let Some(v) = c.get(i).copied().flatten().filter(|v| v.is_finite()) {
                        e[j] = Some(v);
                    }
                }
            }
        }
        if let Some(df) = rt.store.read(&PLAN_ENTRIES)? {
            let (d, s, a) = (col_str(&df, "date"), col_str(&df, "status"), col_str(&df, "activity_id"));
            inp.plan = (0..df.height())
                .filter_map(|i| {
                    let st = match (s[i].as_str(), a[i].is_empty()) {
                        ("skipped", _) => "skipped",
                        ("done", _) | (_, false) => "done",
                        _ => "open",
                    };
                    Some((date(&d[i])?, st))
                })
                .collect();
        }
        inp.vo2max = peaka_core::athlete::resolve_at(rt, asof).ok().and_then(|p| p.num("vo2max"));
        Ok(inp)
    }

    /// Hodnota profilu platná k `asof` (poslední s `valid_from <= asof`).
    fn profile_at(&self, key: &str, asof: NaiveDate) -> Option<&str> {
        let a = asof.to_string();
        self.profile.get(key)?.iter().rev().find(|(vf, _)| vf.get(..10).unwrap_or(vf) <= a.as_str()).map(|(_, v)| v.as_str())
    }
}

/// Předpověď z jednoho zdroje.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Prediction {
    /// garmin | riegel | vdot | coach
    pub source: &'static str,
    pub time_s: f64,
    /// Tempo s/km.
    pub pace: f64,
    /// Z čeho vychází: u Riegela běh nebo úsek, u Garminu přepočet z jiné distance.
    pub basis: Option<Basis>,
    /// Změna předpovědi Garminu za 4 týdny (s, záporná = zrychlení).
    pub trend_s: Option<f64>,
    /// Přirážka za nízký objem u maratonu (%).
    pub volume_pct: Option<f64>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Basis {
    pub date: Option<String>,
    pub name: Option<String>,
    pub distance_m: f64,
    pub time_s: Option<f64>,
    /// Úsek z aktivity (ne celý běh).
    pub segment: bool,
}

/// Riegel: čas na `d2` z výkonu `t1` na `d1`. Exponent 1,06; na maraton z kratšího běhu 1,07
/// (čistý Riegel maraton podceňuje).
pub fn riegel(t1: f64, d1: f64, d2: f64) -> f64 {
    let e = if d2 >= 40000.0 && d1 < 30000.0 { 1.07 } else { 1.06 };
    t1 * (d2 / d1).powf(e)
}

/// Daniels a Gilbert: čas (s) na vzdálenost při daném VDOT (VO2max), bisekcí.
pub fn vdot_time(vdot: f64, d: f64) -> Option<f64> {
    if !(20.0..=90.0).contains(&vdot) || d <= 0.0 {
        return None;
    }
    let need = |t_min: f64| {
        let v = d / t_min; // m/min
        let vo2 = -4.60 + 0.182258 * v + 0.000104 * v * v;
        let pct = 0.8 + 0.1894393 * (-0.012778 * t_min).exp() + 0.2989558 * (-0.1932605 * t_min).exp();
        vo2 / pct
    };
    let (mut lo, mut hi) = (d / 1000.0, d / 50.0); // 60 km/h … 3 km/h
    for _ in 0..80 {
        let mid = (lo + hi) / 2.0;
        if need(mid) > vdot {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Some((lo + hi) / 2.0 * 60.0)
}

/// Tempo z textu `m:ss` nebo rozsahu `m:ss-m:ss` (průměr) v s/km.
pub fn parse_pace(s: &str) -> Option<f64> {
    let one = |p: &str| {
        let (m, s) = p.trim().split_once(':')?;
        let (m, s): (f64, f64) = (m.trim().parse().ok()?, s.trim().parse().ok()?);
        (s < 60.0 && (2.0..=15.0).contains(&m)).then_some(m * 60.0 + s)
    };
    let s = s.trim().trim_matches('"');
    match s.split_once(['-', '–']) {
        Some((a, b)) => Some((one(a)? + one(b)?) / 2.0),
        None => one(s),
    }
}

/// Průměrné km týdně za `WEEKS` týdnů do `end` a jejich variační koeficient (%).
fn weekly(runs: &[Run], end: NaiveDate) -> (f64, Option<f64>) {
    let p = prep(runs, end);
    let km: Vec<f64> = p.weeks.iter().map(|w| w.1).collect();
    let mean = km.iter().sum::<f64>() / km.len() as f64;
    let cv = (mean > 0.0).then(|| (km.iter().map(|k| (k - mean).powi(2)).sum::<f64>() / km.len() as f64).sqrt() / mean * 100.0);
    (mean, cv)
}

/// Přirážka k předpovědi maratonu za objem pod 60 km týdně: 1,5 % za každých 10 km, nejvýš 10 %.
pub fn volume_penalty(distance_m: f64, weekly_km: f64) -> f64 {
    if distance_m < 40000.0 || weekly_km >= 60.0 {
        return 0.0;
    }
    ((60.0 - weekly_km) / 10.0 * 1.5).min(10.0)
}

fn pred(source: &'static str, time_s: f64, d: f64) -> Prediction {
    Prediction { source, time_s, pace: time_s / (d / 1000.0), basis: None, trend_s: None, volume_pct: None }
}

/// Předpovědi ze všech zdrojů, které mají data, k datu `asof`.
pub fn predictions(inp: &Inputs, d: f64, asof: NaiveDate) -> Vec<Prediction> {
    let mut out = vec![];
    // Garmin: předpověď pro nejbližší standardní distanci, přepočtená Riegelem
    let std = [(5000.0, "pred_5k"), (10000.0, "pred_10k"), (21097.5, "pred_half"), (42195.0, "pred_marathon")];
    let (sd, key) = std.into_iter().min_by(|a, b| (a.0 / d).ln().abs().total_cmp(&(b.0 / d).ln().abs())).unwrap();
    let at = |day: NaiveDate| inp.profile_at(key, day).and_then(|v| v.parse::<f64>().ok()).filter(|v| *v > 0.0);
    if let Some(t) = at(asof) {
        let scaled = |t: f64| if (sd - d).abs() <= sd * 0.02 { t * d / sd } else { riegel(t, sd, d) };
        let mut p = pred("garmin", scaled(t), d);
        p.trend_s = at(asof - Duration::days(28)).map(|old| scaled(t) - scaled(old)).filter(|x| x.abs() >= 1.0);
        if (sd - d).abs() > sd * 0.02 {
            p.basis = Some(Basis { date: None, name: None, distance_m: sd, time_s: Some(t), segment: false });
        }
        out.push(p);
    }
    // vlastní výkony: celé běhy a souvislé úseky z kol za 12 týdnů
    let from = asof - Duration::days(PERF_DAYS);
    let min_d = (d * 0.25).max(3000.0);
    let mut best: Option<(f64, Basis)> = None;
    let mut consider = |t: f64, dist: f64, basis: Basis| {
        let p = riegel(t, dist, d);
        if best.as_ref().is_none_or(|b| p < b.0) {
            best = Some((p, basis));
        }
    };
    for r in inp.runs.iter().filter(|r| r.date > from && r.date <= asof) {
        let basis = |dist: f64, t: f64, segment: bool| Basis { date: Some(r.date.to_string()), name: Some(r.name.clone()), distance_m: dist, time_s: Some(t), segment };
        if let Some(t) = r.duration_s.filter(|t| *t > 0.0 && r.distance_m >= min_d) {
            consider(t, r.distance_m, basis(r.distance_m, t, false));
        }
        let Some(laps) = inp.laps.get(&r.id) else { continue };
        for i in 0..laps.len() {
            let (mut dist, mut t) = (0.0, 0.0);
            for l in &laps[i..] {
                dist += l.0;
                t += l.1;
                if dist >= min_d {
                    // celý běh už je započtený
                    if dist < r.distance_m * 0.97 {
                        consider(t, dist, basis(dist, t, true));
                    }
                    break;
                }
            }
        }
    }
    let (wk, _) = weekly(&inp.runs, asof);
    let penalty = volume_penalty(d, wk);
    if let Some((t, b)) = best {
        let mut p = pred("riegel", t * (1.0 + penalty / 100.0), d);
        p.basis = Some(b);
        p.volume_pct = (penalty > 0.0).then_some((penalty * 10.0).round() / 10.0);
        out.push(p);
    }
    if let Some(t) = inp.vo2max.and_then(|v| vdot_time(v, d)) {
        let mut p = pred("vdot", t * (1.0 + penalty / 100.0), d);
        p.volume_pct = (penalty > 0.0).then_some((penalty * 10.0).round() / 10.0);
        out.push(p);
    }
    if let Some(pace) = sheet_pace_key(d).and_then(|k| inp.profile_at(k, asof)).and_then(parse_pace) {
        out.push(pred("coach", pace * d / 1000.0, d));
    }
    out
}

/// Rozsah předpovědí: optimisticky (nejrychlejší) a realisticky (medián), rozptyl v %.
#[derive(Debug, Serialize, PartialEq)]
pub struct Range {
    pub optimistic_s: f64,
    pub realistic_s: f64,
    /// (nejpomalejší − nejrychlejší) / medián × 100; jen z víc zdrojů.
    pub spread_pct: Option<f64>,
}

pub fn range(preds: &[Prediction]) -> Option<Range> {
    let mut t: Vec<f64> = preds.iter().map(|p| p.time_s).collect();
    t.sort_by(f64::total_cmp);
    let n = t.len();
    if n == 0 {
        return None;
    }
    let median = if n % 2 == 1 { t[n / 2] } else { (t[n / 2 - 1] + t[n / 2]) / 2.0 };
    Some(Range { optimistic_s: t[0], realistic_s: median, spread_pct: (n > 1).then(|| ((t[n - 1] - t[0]) / median * 1000.0).round() / 10.0) })
}

/// Hodnocení cíle: on_track | ambitious | out_of_reach; `diff_pct` kladné = cíl rychlejší než realistický odhad.
#[derive(Debug, Serialize, PartialEq)]
pub struct Verdict {
    pub level: &'static str,
    pub diff_pct: f64,
}

pub fn verdict(goal: f64, r: &Range) -> Verdict {
    let diff_pct = ((r.realistic_s - goal) / r.realistic_s * 1000.0).round() / 10.0;
    let level = if goal >= r.realistic_s * 0.99 {
        "on_track"
    } else if goal >= r.optimistic_s * 0.99 {
        "ambitious"
    } else {
        "out_of_reach"
    };
    Verdict { level, diff_pct }
}

/// Bod připravenosti: hodnota, doporučené pásmo a tón (ok | warn | bad).
#[derive(Debug, Serialize, PartialEq)]
pub struct Check {
    pub key: &'static str,
    pub value: f64,
    pub low: Option<f64>,
    pub high: Option<f64>,
    pub tone: &'static str,
    /// Doplňující číslo (stabilita objemu, počet tempových tréninků, vynechané tréninky…).
    pub extra: Option<f64>,
}

fn tone_min(v: f64, low: f64, warn_ratio: f64) -> &'static str {
    if v >= low {
        "ok"
    } else if v >= low * warn_ratio {
        "warn"
    } else {
        "bad"
    }
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

/// Kilometry v cílovém tempu (±3 %) a počet tréninků s aspoň 2 km rychleji než cílové tempo +3 %.
fn goal_pace_work(inp: &Inputs, from: NaiveDate, to: NaiveDate, pace: f64) -> (f64, usize) {
    let (mut km, mut sessions) = (0.0, 0);
    for r in inp.runs.iter().filter(|r| r.date > from && r.date <= to) {
        let Some(laps) = inp.laps.get(&r.id) else { continue };
        let mut quality = 0.0;
        for (d, t) in laps.iter().filter(|(d, _)| *d >= 200.0) {
            let p = t / (d / 1000.0);
            if (p - pace).abs() <= pace * 0.03 {
                km += d / 1000.0;
            }
            if p <= pace * 1.03 {
                quality += d;
            }
        }
        if quality >= 2000.0 {
            sessions += 1;
        }
    }
    (round1(km), sessions)
}

/// Průměr hodnoty zdraví (index `j`) za dny `(to - days, to]`.
fn health_avg(inp: &Inputs, j: usize, to: NaiveDate, days: i64) -> Option<f64> {
    let v: Vec<f64> = inp.health.range(to - Duration::days(days - 1)..=to).filter_map(|(_, e)| e[j]).collect();
    (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
}

/// Připravenost z tréninku k datu `asof` pro závod `race_date`.
pub fn checks(inp: &Inputs, d: f64, race_date: NaiveDate, asof: NaiveDate, target_pace: Option<f64>) -> Vec<Check> {
    let k = Kind::of(d).idx();
    let mut out = vec![];
    let (wk, cv) = weekly(&inp.runs, asof);
    let (lo, hi) = WEEKLY_KM[k];
    let mut tone = tone_min(wk, lo, 0.75);
    if tone == "ok" && cv.is_some_and(|c| c > 35.0) {
        tone = "warn";
    }
    out.push(Check { key: "weekly_km", value: round1(wk), low: Some(lo), high: Some(hi), tone, extra: cv.map(f64::round) });

    let p = prep(&inp.runs, asof);
    let longest = p.longest.as_ref().map_or(0.0, |l| l.distance_m / 1000.0);
    let (lo, hi) = LONGEST_KM[k];
    out.push(Check { key: "longest_km", value: round1(longest), low: Some(lo), high: Some(hi), tone: tone_min(longest, lo, 0.8), extra: None });

    let first = p.weeks[0].0;
    let long = inp.runs.iter().filter(|r| r.date >= first && r.date <= asof && r.distance_m / 1000.0 >= lo * 0.8).count() as f64;
    out.push(Check { key: "long_runs", value: long, low: Some(LONG_RUNS[k]), high: None, tone: tone_min(long, LONG_RUNS[k], 0.5), extra: Some(round1(lo * 0.8)) });

    if let Some(pace) = target_pace {
        let (km, sessions) = goal_pace_work(inp, asof - Duration::weeks(WEEKS), asof, pace);
        out.push(Check { key: "goal_pace_km", value: km, low: Some(GOAL_PACE_KM[k]), high: None, tone: tone_min(km, GOAL_PACE_KM[k], 0.5), extra: Some(sessions as f64) });
    }

    let past: Vec<&str> = inp.plan.iter().filter(|(pd, _)| *pd >= first && *pd < asof.min(race_date)).map(|(_, s)| *s).collect();
    if !past.is_empty() {
        let done = past.iter().filter(|s| **s == "done").count() as f64;
        let pct = (done / past.len() as f64 * 100.0).round();
        let tone = if pct >= 80.0 { "ok" } else if pct >= 60.0 { "warn" } else { "bad" };
        out.push(Check { key: "plan", value: pct, low: Some(80.0), high: None, tone, extra: Some(past.len() as f64 - done) });
    }

    // ACWR: ze zátěže Garminu (posledních 7 dní), jinak z km (7 dní proti průměru 4 týdnů)
    let garmin = inp.health.range(asof - Duration::days(6)..=asof).rev().find_map(|(_, e)| Some(e[3]? / e[4].filter(|c| *c > 0.0)?));
    let km_in = |from: i64, to: i64| -> f64 {
        inp.runs.iter().filter(|r| r.date > asof - Duration::days(from) && r.date <= asof - Duration::days(to)).map(|r| r.distance_m / 1000.0).sum()
    };
    let acwr = garmin.or_else(|| {
        let chronic = km_in(28, 0) / 4.0;
        (chronic > 0.0).then(|| km_in(7, 0) / chronic)
    });
    if let Some(a) = acwr {
        let tone = if (0.8..=1.3).contains(&a) { "ok" } else if (0.6..=1.5).contains(&a) { "warn" } else { "bad" };
        out.push(Check { key: "acwr", value: (a * 100.0).round() / 100.0, low: Some(0.8), high: Some(1.3), tone, extra: Some(if garmin.is_some() { 1.0 } else { 0.0 }) });
    }

    // taper: pokles km za posledních 7 dní proti průměru týdnů 3–8 před závodem
    let days_left = (race_date - asof).num_days();
    if (0..=21).contains(&days_left) {
        let base_end = race_date - Duration::days(14);
        let base: f64 = inp.runs.iter().filter(|r| r.date > base_end - Duration::weeks(6) && r.date <= base_end).map(|r| r.distance_m / 1000.0).sum::<f64>() / 6.0;
        if base > 0.0 {
            let drop = ((1.0 - km_in(7, 0) / base) * 100.0).round();
            let (lo, hi) = match days_left {
                0..=7 => (40.0, 60.0),
                8..=14 => (20.0, 40.0),
                _ => (0.0, 25.0),
            };
            let tone = if (lo..=hi).contains(&drop) { "ok" } else if (lo - 15.0..=hi + 15.0).contains(&drop) { "warn" } else { "bad" };
            out.push(Check { key: "taper", value: drop, low: Some(lo), high: Some(hi), tone, extra: Some(days_left as f64) });
        }
    }

    // regenerace: posledních 7 dní proti 28 dnům před nimi
    let base_to = asof - Duration::days(7);
    if let (Some(now), Some(base)) = (health_avg(inp, 0, asof, 7), health_avg(inp, 0, base_to, 28)) {
        let pct = round1((now - base) / base * 100.0);
        let tone = if pct >= -5.0 { "ok" } else if pct >= -10.0 { "warn" } else { "bad" };
        out.push(Check { key: "hrv", value: pct, low: Some(-5.0), high: None, tone, extra: Some(now.round()) });
    }
    if let (Some(now), Some(base)) = (health_avg(inp, 1, asof, 7), health_avg(inp, 1, base_to, 28)) {
        let diff = round1(now - base);
        let tone = if diff <= 2.0 { "ok" } else if diff <= 5.0 { "warn" } else { "bad" };
        out.push(Check { key: "rhr", value: diff, low: None, high: Some(2.0), tone, extra: Some(now.round()) });
    }
    if let Some(s) = health_avg(inp, 2, asof, 7) {
        let h = round1(s / 3600.0);
        out.push(Check { key: "sleep", value: h, low: Some(7.0), high: None, tone: tone_min(h, 7.0, 6.0 / 7.0), extra: None });
    }
    // běžecká tolerance z Garminu: nárazová zátěž proti snesitelné (jen před závodem, čerstvá)
    if days_left >= 0 {
        if let Some(v) = inp.profile_at("garmin.running_tolerance", asof).and_then(|v| serde_json::from_str::<serde_json::Value>(v).ok()) {
            let fresh = v["date"].as_str().and_then(date).is_some_and(|dd| (asof - dd).num_days() <= 7);
            if let (true, Some(l), Some(t)) = (fresh, v["load"].as_f64(), v["tolerance"].as_f64().filter(|t| *t > 0.0)) {
                let pct = (l / t * 100.0).round();
                let tone = if pct <= 100.0 { "ok" } else if pct <= 115.0 { "warn" } else { "bad" };
                out.push(Check { key: "tolerance", value: pct, low: None, high: Some(100.0), tone, extra: Some(l.round()) });
            }
        }
    }
    out
}

/// Mezičas po kilometrech: kumulativní čas rovnoměrně a s negative splitem (první polovina o 1 %
/// pomaleji, druhá o 1 % rychleji; celkový čas stejný).
#[derive(Debug, Serialize, PartialEq)]
pub struct Split {
    pub km: f64,
    pub even_s: f64,
    pub negative_s: f64,
}

pub fn splits(target_s: f64, d: f64) -> Vec<Split> {
    let pace = target_s / (d / 1000.0);
    let half = d / 2000.0;
    let total_km = d / 1000.0;
    let mut out = vec![];
    let mut km: f64 = 1.0;
    loop {
        let k = km.min(total_km);
        let neg = if k <= half { k * pace * 1.01 } else { half * pace * 1.01 + (k - half) * pace * 0.99 };
        out.push(Split { km: round1(k), even_s: (k * pace).round(), negative_s: neg.round() });
        if km >= total_km - 1e-9 {
            break;
        }
        km += 1.0;
    }
    out
}

/// Doporučení: cílový čas a tempo realisticky a ambiciózně, mezičasy pro zvolený cíl.
#[derive(Debug, Serialize, PartialEq)]
pub struct Plan {
    pub realistic_s: f64,
    pub ambitious_s: f64,
    /// Čas, pro který jsou mezičasy: cíl, pokud je v dosahu, jinak realistický odhad.
    pub target_s: f64,
    /// Navržený upravený cíl, když ten zadaný je mimo dosah.
    pub adjusted_s: Option<f64>,
    pub splits: Vec<Split>,
}

/// Výsledek po závodě: čas, rozdíl proti cíli a chyba každé předpovědi.
#[derive(Debug, Serialize, PartialEq)]
pub struct Outcome {
    pub time_s: f64,
    pub pace: f64,
    pub vs_goal_s: Option<f64>,
    /// (zdroj, chyba v %, kladná = předpověď byla pomalejší než výsledek)
    pub errors: Vec<(&'static str, f64)>,
    pub best: Option<&'static str>,
}

#[derive(Debug, Serialize)]
pub struct RaceInfo {
    pub id: String,
    pub name: String,
    pub date: String,
    pub days: i64,
    pub distance_m: Option<f64>,
    pub goal_s: Option<f64>,
    pub goal_pace: Option<f64>,
    pub note: String,
    pub kind: Option<Kind>,
}

/// Odpověď `GET /m/race-prep/zavod/{id}`.
#[derive(Debug, Serialize)]
pub struct Detail {
    pub race: RaceInfo,
    /// Den, ke kterému se počítá (dnes, u proběhlého závodu den před ním).
    pub asof: String,
    pub predictions: Vec<Prediction>,
    pub range: Option<Range>,
    pub verdict: Option<Verdict>,
    pub checks: Vec<Check>,
    pub plan: Option<Plan>,
    pub outcome: Option<Outcome>,
    pub weeks: Vec<(String, f64)>,
}

pub fn detail(inp: &Inputs, r: &Race, today: NaiveDate) -> Detail {
    let past = r.date < today;
    let asof = if past { r.date - Duration::days(1) } else { today };
    let (preds, rng) = match r.distance_m {
        Some(d) => {
            let p = predictions(inp, d, asof);
            let rg = range(&p);
            (p, rg)
        }
        None => (vec![], None),
    };
    let verdict = r.goal_s.zip(rng.as_ref()).map(|(g, rg)| verdict(g, rg));
    let plan = r.distance_m.zip(rng.as_ref()).map(|(d, rg)| {
        let ok = verdict.as_ref().is_some_and(|v| v.level != "out_of_reach");
        let ambitious_s = match (r.goal_s, ok) {
            (Some(g), true) if g < rg.realistic_s => g,
            _ => rg.optimistic_s,
        };
        let target_s = if ok { r.goal_s.unwrap_or(rg.realistic_s) } else { rg.realistic_s };
        Plan {
            realistic_s: rg.realistic_s.round(),
            ambitious_s: ambitious_s.round(),
            target_s: target_s.round(),
            adjusted_s: (verdict.as_ref().is_some_and(|v| v.level == "out_of_reach")).then(|| rg.realistic_s.round()),
            splits: splits(target_s, d),
        }
    });
    let target_pace = goal_pace(r).or_else(|| Some(rng.as_ref()?.realistic_s / (r.distance_m? / 1000.0)));
    let checks = r.distance_m.map(|d| checks(inp, d, r.date, asof, target_pace)).unwrap_or_default();
    let outcome = past.then(|| race_result(r, &inp.runs)).flatten().and_then(|res| {
        let t = res.duration_s?;
        let errors: Vec<(&'static str, f64)> = preds.iter().map(|p| (p.source, round1((p.time_s - t) / t * 100.0))).collect();
        let best = errors.iter().min_by(|a, b| a.1.abs().total_cmp(&b.1.abs())).map(|e| e.0);
        Some(Outcome { time_s: t, pace: t / (res.distance_m / 1000.0), vs_goal_s: r.goal_s.map(|g| t - g), errors, best })
    });
    let weeks = prep(&inp.runs, asof).weeks.iter().map(|(d, k)| (d.to_string(), round1(*k))).collect();
    Detail {
        race: RaceInfo {
            id: r.id.clone(),
            name: r.name.clone(),
            date: r.date.to_string(),
            days: (r.date - today).num_days(),
            distance_m: r.distance_m,
            goal_s: r.goal_s,
            goal_pace: goal_pace(r),
            note: r.note.clone(),
            kind: r.distance_m.map(Kind::of),
        },
        asof: asof.to_string(),
        predictions: preds,
        range: rng,
        verdict,
        checks,
        plan,
        outcome,
        weeks,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }
    fn run(id: &str, date: NaiveDate, km: f64, min: f64) -> Run {
        Run { id: id.into(), date, name: format!("{km} km"), distance_m: km * 1000.0, duration_s: Some(min * 60.0) }
    }

    #[test]
    fn vzorce() {
        // Riegel 10 km za 50 min → půlmaraton ≈ 1:50:4x
        let t = riegel(3000.0, 10000.0, 21097.5);
        assert!((t - 6619.2).abs() < 1.0, "{t}");
        assert!(riegel(6600.0, 21097.5, 42195.0) > 6600.0 * 2.0_f64.powf(1.06));
        // VDOT 50: 5 km ≈ 19:57, maraton ≈ 3:10:49 (Danielsovy tabulky)
        assert!((vdot_time(50.0, 5000.0).unwrap() - 1197.0).abs() < 8.0);
        assert!((vdot_time(50.0, 42195.0).unwrap() - 11449.0).abs() < 60.0);
        assert_eq!(vdot_time(5.0, 5000.0), None);
        assert_eq!(parse_pace("5:30"), Some(330.0));
        assert_eq!(parse_pace("\"5:35-5:45\""), Some(340.0));
        assert_eq!(parse_pace("rychle"), None);
        assert_eq!(volume_penalty(42195.0, 30.0), 4.5);
        assert_eq!(volume_penalty(42195.0, 0.0), 9.0);
        assert_eq!(volume_penalty(21097.5, 10.0), 0.0);
        assert_eq!(Kind::of(21097.5), Kind::Half);
    }

    #[test]
    fn rozsah_a_hodnoceni() {
        let p = |t| pred("riegel", t, 10000.0);
        let r = range(&[p(3000.0), p(2900.0), p(3150.0)]).unwrap();
        assert_eq!((r.optimistic_s, r.realistic_s, r.spread_pct), (2900.0, 3000.0, Some(8.3)));
        assert_eq!(verdict(3010.0, &r).level, "on_track");
        assert_eq!(verdict(2950.0, &r), Verdict { level: "ambitious", diff_pct: 1.7 });
        assert_eq!(verdict(2700.0, &r).level, "out_of_reach");
        assert_eq!(range(&[p(3000.0)]).unwrap().spread_pct, None);
        assert!(range(&[]).is_none());
    }

    #[test]
    fn mezicasy() {
        let s = splits(6300.0, 21097.5);
        assert_eq!(s.len(), 22);
        assert_eq!(s.last().unwrap().km, 21.1);
        assert_eq!(s.last().unwrap().even_s, 6300.0);
        assert!((s.last().unwrap().negative_s - 6300.0).abs() <= 1.0);
        assert!(s[0].negative_s > s[0].even_s);
    }

    #[test]
    fn predpovedi_a_pripravenost() {
        let today = d(2026, 4, 1);
        let mut inp = Inputs::default();
        // 8 týdnů po ~40 km, dlouhé běhy 18–20 km, jeden tempový trénink
        for w in 0..8 {
            let mon = d(2026, 2, 2) + Duration::weeks(w);
            inp.runs.push(run(&format!("e{w}"), mon, 10.0, 60.0));
            inp.runs.push(run(&format!("t{w}"), mon + Duration::days(2), 12.0, 66.0));
            inp.runs.push(run(&format!("l{w}"), mon + Duration::days(5), 18.0 + (w % 3) as f64, 115.0));
        }
        // úseky: 4 × 2 km po 9:00 (4:30/km) uvnitř tempového běhu
        inp.laps.insert("t3".into(), vec![(2000.0, 720.0), (2000.0, 540.0), (2000.0, 540.0), (2000.0, 540.0), (2000.0, 540.0), (2000.0, 720.0)]);
        inp.profile.insert("pred_half".into(), vec![("2026-02-01".into(), "6300".into()), ("2026-03-20".into(), "6200".into())]);
        inp.profile.insert("pace_thalf".into(), vec![("2026-01-01".into(), "\"5:00\"".into())]);
        inp.vo2max = Some(48.0);
        inp.plan = vec![(d(2026, 3, 2), "done"), (d(2026, 3, 3), "open"), (d(2026, 3, 4), "done"), (d(2026, 3, 5), "skipped"), (d(2026, 3, 6), "done")];
        for i in 0..40 {
            let day = today - Duration::days(i);
            inp.health.insert(day, [Some(if i < 7 { 40.0 } else { 50.0 }), Some(48.0), Some(7.5 * 3600.0), None, None]);
        }
        let half = 21097.5;
        let p = predictions(&inp, half, today);
        let src: Vec<&str> = p.iter().map(|x| x.source).collect();
        assert_eq!(src, ["garmin", "riegel", "vdot", "coach"]);
        assert_eq!(p[0].time_s, 6200.0);
        assert_eq!(p[0].trend_s, Some(-100.0));
        // nejlepší výkon je úsek z kol (nejkratší souvislý přes čtvrtinu distance: 3 × 2 km po 4:30), ne celý běh
        let b = p[1].basis.as_ref().unwrap();
        assert!(b.segment && b.distance_m == 6000.0 && b.time_s == Some(1620.0), "{b:?}");
        assert!((p[3].time_s - 6329.25).abs() < 0.1);

        let race = Race { id: "r".into(), date: d(2026, 4, 12), name: "Půlka".into(), distance_m: Some(half), goal_s: Some(5400.0), note: String::new() };
        let det = detail(&inp, &race, today);
        assert_eq!(det.verdict.as_ref().unwrap().level, "out_of_reach");
        let plan = det.plan.as_ref().unwrap();
        assert_eq!(plan.adjusted_s, Some(plan.realistic_s));
        assert_eq!(plan.target_s, plan.realistic_s);
        let c: HashMap<&str, &Check> = det.checks.iter().map(|c| (c.key, c)).collect();
        assert_eq!(c["longest_km"].tone, "ok");
        assert_eq!(c["plan"].value, 60.0);
        assert_eq!(c["plan"].extra, Some(2.0));
        assert_eq!(c["hrv"].tone, "bad", "HRV o 20 % níž");
        assert_eq!(c["rhr"].tone, "ok");
        assert_eq!(c["sleep"].tone, "ok");
        assert!(c.contains_key("taper") && c.contains_key("acwr"));
        assert!(det.outcome.is_none());

        // po závodě: výsledek a nejpřesnější předpověď
        inp.runs.push(run("race", d(2026, 4, 12), 21.2, 104.0));
        let det = detail(&inp, &race, d(2026, 4, 13));
        let o = det.outcome.unwrap();
        assert_eq!(o.time_s, 6240.0);
        assert_eq!(o.vs_goal_s, Some(840.0));
        assert_eq!(o.best, Some("garmin"));
        assert_eq!(det.asof, "2026-04-11");
    }
}
