//! Souhrn jednoho tréninku pro AI rozbor (#316): trénink proti podobným za posledních 12 týdnů.
//!
//! Do modelu jdou čísla a to, co běžec zapsal v aplikaci nebo do hodinek (#321, #325): RPE, pocit
//! z hodinek, zdravotní potíže, důvod úpravy a poznámka. Pocity z tabulky trenéra se neposílají.
//! Žádný název aktivity ani poloha. Porovnání (medián podobných, rozdíly, rozjezd tepu, rozptyl
//! úseků, délka proti plánu) spočítá Peaka; model z nich jen napíše text.
use chrono::{Duration, NaiveDate};
use peaka_core::{
    runtime::Runtime,
    schema::{ACTIVITIES, ACTIVITY_FEEL, ACTIVITY_LAPS, HEALTH_DAILY, PLAN_ENTRIES, WELLNESS},
    web::{col_f64, col_str},
};
use serde::Serialize;
use std::collections::HashMap;

/// Jak daleko do minulosti hledat podobné tréninky.
pub const WEEKS: i64 = 12;
const MAX_SIMILAR: usize = 8;
/// Tolerance délky (běhu nebo úseku) u podobných.
const TOLERANCE: f64 = 0.25;
const PLAN_TEXT_MAX: usize = 160;
/// Nejdelší popis pocitu, který se pošle.
const FEELING_MAX: usize = 600;
/// Kolo o tolik pomalejší než medián (zastávka, chůze) se do rozjezdu tepu nepočítá.
const SLOW_LAP: f64 = 1.25;

/// Souhrn, který jde do modelu (a do náhledu „co se poslalo“).
#[derive(Debug, Serialize, PartialEq)]
pub struct ActSummary {
    /// `intervals` (úseky s pauzami z hodinek) nebo `continuous`
    pub kind: &'static str,
    pub activity: Run,
    /// co běžec zapsal u aktivity v aplikaci a do hodinek (#325)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runner: Option<Runner>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan: Option<Plan>,
    pub day: Day,
    /// zdraví 1–2 dny po tréninku (jen když už data jsou)
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub days_after: Vec<After>,
    pub athlete: Athlete,
    /// podobné tréninky, nejnovější první
    pub similar: Vec<Run>,
    /// trénink proti mediánu podobných; chybí, když podobné nejsou
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comparison: Option<Comparison>,
}

#[derive(Debug, Default, Serialize, PartialEq)]
pub struct Run {
    pub date: String,
    /// jen u podobných: před kolika dny proti rozebíranému tréninku
    #[serde(skip_serializing_if = "Option::is_none")]
    pub days_before: Option<i64>,
    pub sport: String,
    pub distance_km: f64,
    pub duration: String,
    /// průměrné tempo m:ss na km (jen u běhu)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pace: Option<String>,
    pub avg_hr: Option<f64>,
    pub max_hr: Option<f64>,
    pub elevation_m: Option<f64>,
    /// metry na jeden úder srdce (rychlost / tep); vyšší = úspornější
    pub efficiency: Option<f64>,
    pub aerobic_te: Option<f64>,
    /// pocitová náročnost 1–10
    pub rpe: Option<f64>,
    /// rozjezd tepu proti tempu: o kolik % klesla efektivita v druhé půlce (souvislý běh)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hr_drift_pct: Option<f64>,
    /// kola vynechaná z rozjezdu tepu, protože byla výrazně pomalejší (zastávka, chůze)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slow_laps: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub work: Option<Work>,
}

/// Úseky intervalového tréninku.
#[derive(Debug, Serialize, PartialEq)]
pub struct Work {
    pub reps: usize,
    /// medián délky úseku
    pub rep_km: f64,
    pub rep_time: String,
    pub pace: String,
    pub avg_hr: Option<f64>,
    /// rozptyl tempa úseků (variační koeficient, %); nízký = vyrovnané
    pub pace_spread_pct: f64,
    pub first_rep_pace: String,
    pub last_rep_pace: String,
    /// průměrný tep v pauzách
    pub recovery_hr: Option<f64>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Plan {
    /// text plánu od trenérky
    pub text: String,
    pub status: String,
    /// plánovaná vzdálenost vyčtená z textu („12-18“), jen když je v textu jediná
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distance_km: Option<String>,
    /// `shorter`, `as_planned` nebo `longer` proti plánované vzdálenosti
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distance_vs_plan: Option<&'static str>,
}

/// Zápis běžce (#325). Zdravotní potíže a důvod úpravy jsou volby z aplikace, ne domněnky.
#[derive(Debug, Default, Serialize, PartialEq)]
pub struct Runner {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub health_issues: Vec<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pain_where: Option<String>,
    /// proč byl trénink zkrácený nebo upravený
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changed_because_of: Option<&'static str>,
    /// pocit zadaný v hodinkách po aktivitě
    #[serde(skip_serializing_if = "Option::is_none")]
    pub watch_feel: Option<&'static str>,
    /// vlastní poznámka, jak se běželo
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Default, Serialize, PartialEq)]
pub struct After {
    /// kolik dní po tréninku
    pub day: i64,
    pub hrv: Option<f64>,
    pub rhr: Option<f64>,
    pub sick: bool,
}

fn health_word(c: &str) -> Option<&'static str> {
    Some(match c {
        "stomach" => "stomach or digestive problems",
        "ill" => "cold or illness",
        "pain" => "pain",
        "fatigue" => "fatigue",
        "other" => "other health issue",
        _ => return None,
    })
}

fn changed_word(c: &str) -> Option<&'static str> {
    Some(match c {
        "health" => "health issues",
        "time" => "lack of time",
        "weather" => "weather",
        "motivation" => "low motivation",
        "other" => "other reason",
        _ => return None,
    })
}

fn watch_feel_word(v: f64) -> Option<&'static str> {
    if !(0.0..=100.0).contains(&v) {
        return None;
    }
    Some(["very weak", "weak", "normal", "strong", "very strong"][((v / 25.0).round() as usize).min(4)])
}

/// Plánovaná vzdálenost v km z textu plánu: (od, do). Jen když je v textu jediný údaj v km a nejde
/// o úseky („6x1km“), jinak by se porovnávalo s délkou úseku nebo rozklusu.
fn plan_km(text: &str) -> Option<(f64, f64)> {
    let t = text.to_lowercase().replace(',', ".").replace(['–', '—'], "-");
    let b = t.as_bytes();
    let mut found = vec![];
    let mut i = 0;
    while let Some(p) = t[i..].find("km") {
        let end = i + p;
        i = end + 2;
        let mut j = end;
        while j > 0 && b[j - 1] == b' ' {
            j -= 1;
        }
        let num_start = |mut k: usize| {
            while k > 0 && (b[k - 1].is_ascii_digit() || b[k - 1] == b'.') {
                k -= 1;
            }
            k
        };
        let k = num_start(j);
        let Ok(hi) = t[k..j].parse::<f64>() else { continue };
        let mut lo = hi;
        let mut m = k;
        while m > 0 && b[m - 1] == b' ' {
            m -= 1;
        }
        if m > 0 && b[m - 1] == b'x' {
            return None; // úseky
        }
        if m > 0 && b[m - 1] == b'-' {
            let mut q = m - 1;
            while q > 0 && b[q - 1] == b' ' {
                q -= 1;
            }
            let s0 = num_start(q);
            if let Ok(v) = t[s0..q].parse::<f64>() {
                lo = v;
            }
        }
        found.push((lo.min(hi), lo.max(hi)));
    }
    match found.as_slice() {
        [one] if one.0 > 0.0 => Some(*one),
        _ => None,
    }
}

fn vs_plan(km: f64, (lo, hi): (f64, f64)) -> &'static str {
    if km < lo * 0.9 {
        "shorter"
    } else if km > hi * 1.1 {
        "longer"
    } else {
        "as_planned"
    }
}

#[derive(Debug, Default, Serialize, PartialEq)]
pub struct Day {
    pub hrv: Option<f64>,
    /// průměr HRV za 4 týdny před tím dnem
    pub hrv_28d: Option<f64>,
    pub rhr: Option<f64>,
    pub rhr_28d: Option<f64>,
    pub sleep_h: Option<f64>,
    /// Garmin readiness 0–100
    pub readiness: Option<f64>,
    pub sick: bool,
}

#[derive(Debug, Default, Serialize, PartialEq)]
pub struct Athlete {
    pub max_hr: Option<f64>,
    pub lt_hr: Option<f64>,
    pub lt_pace: Option<String>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Comparison {
    pub similar_count: usize,
    /// rozdíl tempa proti mediánu v s/km (záporné = rychlejší)
    pub pace_s_vs_median: Option<f64>,
    pub hr_vs_median: Option<f64>,
    /// rozdíl efektivity proti mediánu v % (kladné = úspornější)
    pub efficiency_pct_vs_median: Option<f64>,
    pub work_pace_s_vs_median: Option<f64>,
    pub work_hr_vs_median: Option<f64>,
    pub rpe_vs_median: Option<f64>,
}

#[derive(Debug, Clone)]
struct Lap {
    dist: f64,
    dur: f64,
    hr: Option<f64>,
    intensity: String,
}

#[derive(Debug, Clone)]
struct WorkRaw {
    reps: usize,
    rep_m: f64,
    rep_s: f64,
    /// s/km
    pace: f64,
    hr: Option<f64>,
    cv: f64,
    first: f64,
    last: f64,
    rec_hr: Option<f64>,
}

#[derive(Debug, Clone)]
struct Facts {
    id: String,
    date: NaiveDate,
    sport: String,
    dist: f64,
    dur: f64,
    hr: Option<f64>,
    max_hr: Option<f64>,
    elev: Option<f64>,
    te: Option<f64>,
    rpe: Option<f64>,
    work: Option<WorkRaw>,
    drift: Option<f64>,
    slow: usize,
}

fn date(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s.get(..10)?, "%Y-%m-%d").ok()
}

fn r1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn r2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn clock(s: f64) -> String {
    let s = s.round() as i64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

fn median(mut v: Vec<f64>) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    let n = v.len();
    Some(if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 })
}

fn is_run(sport: &str) -> bool {
    sport.contains("running")
}

fn clean_text(s: &str, max: usize) -> String {
    let t: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.chars().count() > max {
        t.chars().take(max - 1).collect::<String>() + "…"
    } else {
        t
    }
}

fn pos(v: Option<f64>) -> Option<f64> {
    v.filter(|v| v.is_finite() && *v > 0.0)
}

/// Průměr vážený časem.
fn weighted(laps: &[&Lap], f: impl Fn(&Lap) -> Option<f64>) -> Option<f64> {
    let (sum, w) = laps.iter().filter_map(|l| f(l).map(|v| (v * l.dur, l.dur))).fold((0.0, 0.0), |a, b| (a.0 + b.0, a.1 + b.1));
    (w > 0.0).then_some(sum / w)
}

/// Úseky s pauzami: aspoň dva pracovní úseky (INTERVAL/ACTIVE) a aspoň jedna pauza. Při úsecích
/// různé délky (rovinky 100 m a pak 6× 1 km) se bere hlavní série: úseky podobné délky s největším
/// součtem času.
fn work_of(laps: &[Lap]) -> Option<WorkRaw> {
    let all: Vec<&Lap> = laps.iter().filter(|l| matches!(l.intensity.as_str(), "INTERVAL" | "ACTIVE") && l.dist > 0.0 && l.dur > 0.0).collect();
    let work: Vec<&Lap> = all
        .iter()
        .map(|a| all.iter().copied().filter(|b| near(b.dist, a.dist)).collect::<Vec<&Lap>>())
        .max_by(|x, y| x.iter().map(|l| l.dur).sum::<f64>().total_cmp(&y.iter().map(|l| l.dur).sum::<f64>()))
        .unwrap_or_default();
    let rec: Vec<&Lap> = laps.iter().filter(|l| matches!(l.intensity.as_str(), "RECOVERY" | "REST")).collect();
    if work.len() < 2 || rec.is_empty() {
        return None;
    }
    let paces: Vec<f64> = work.iter().map(|l| l.dur / (l.dist / 1000.0)).collect();
    let mean = paces.iter().sum::<f64>() / paces.len() as f64;
    let sd = (paces.iter().map(|p| (p - mean).powi(2)).sum::<f64>() / paces.len() as f64).sqrt();
    let (m, s): (f64, f64) = (work.iter().map(|l| l.dist).sum(), work.iter().map(|l| l.dur).sum());
    Some(WorkRaw {
        reps: work.len(),
        rep_m: median(work.iter().map(|l| l.dist).collect())?,
        rep_s: median(work.iter().map(|l| l.dur).collect())?,
        pace: s / (m / 1000.0),
        hr: weighted(&work, |l| l.hr),
        cv: if mean > 0.0 { sd / mean * 100.0 } else { 0.0 },
        first: paces[0],
        last: *paces.last()?,
        rec_hr: weighted(&rec, |l| l.hr),
    })
}

/// Rozjezd tepu proti tempu u souvislého běhu: efektivita (rychlost / tep) první a druhé půlky
/// podle času, bez rozklusu a výklusu. Kladné = v druhé půlce víc tepu na stejné tempo.
/// Kola výrazně pomalejší než medián (zastávka, chůze) se vynechají a vrátí se jejich počet,
/// jinak by zastávka vypadala jako únava (#321).
fn drift_of(laps: &[Lap]) -> (Option<f64>, usize) {
    let main: Vec<&Lap> = laps.iter().filter(|l| !matches!(l.intensity.as_str(), "WARMUP" | "COOLDOWN" | "REST" | "RECOVERY") && l.dist > 0.0 && l.dur > 0.0 && pos(l.hr).is_some()).collect();
    let Some(mid) = median(main.iter().map(|l| l.dur / l.dist).collect()) else { return (None, 0) };
    let n = main.len();
    let main: Vec<&Lap> = main.into_iter().filter(|l| l.dur / l.dist <= mid * SLOW_LAP).collect();
    let slow = n - main.len();
    (drift_main(main), slow)
}

fn drift_main(main: Vec<&Lap>) -> Option<f64> {
    let total: f64 = main.iter().map(|l| l.dur).sum();
    if main.len() < 4 || total < 20.0 * 60.0 {
        return None;
    }
    let mut t = 0.0;
    let (mut a, mut b) = (vec![], vec![]);
    for l in main {
        if t + l.dur / 2.0 <= total / 2.0 {
            a.push(l);
        } else {
            b.push(l);
        }
        t += l.dur;
    }
    let eff = |ls: &[&Lap]| weighted(ls, |l| Some((l.dist / l.dur) / l.hr?));
    let (e1, e2) = (eff(&a)?, eff(&b)?);
    (e1 > 0.0 && e2 > 0.0).then(|| r1((e1 / e2 - 1.0) * 100.0))
}

fn efficiency(f: &Facts) -> Option<f64> {
    let hr = pos(f.hr)?;
    (f.dist > 0.0 && f.dur > 0.0).then(|| r2(f.dist / f.dur * 60.0 / hr))
}

fn pace(f: &Facts) -> Option<f64> {
    (is_run(&f.sport) && f.dist > 0.0 && f.dur > 0.0).then_some(f.dur / (f.dist / 1000.0))
}

fn run_of(f: &Facts, base: Option<NaiveDate>) -> Run {
    Run {
        date: f.date.to_string(),
        days_before: base.map(|b| (b - f.date).num_days()),
        sport: f.sport.clone(),
        distance_km: r2(f.dist / 1000.0),
        duration: clock(f.dur),
        pace: pace(f).map(clock),
        avg_hr: pos(f.hr).map(f64::round),
        max_hr: pos(f.max_hr).map(f64::round),
        elevation_m: f.elev.filter(|v| v.is_finite()).map(f64::round),
        efficiency: efficiency(f),
        aerobic_te: pos(f.te).map(r1),
        rpe: pos(f.rpe),
        hr_drift_pct: f.drift,
        slow_laps: (f.slow > 0).then_some(f.slow),
        work: f.work.as_ref().map(|w| Work {
            reps: w.reps,
            rep_km: r2(w.rep_m / 1000.0),
            rep_time: clock(w.rep_s),
            pace: clock(w.pace),
            avg_hr: pos(w.hr).map(f64::round),
            pace_spread_pct: r1(w.cv),
            first_rep_pace: clock(w.first),
            last_rep_pace: clock(w.last),
            recovery_hr: pos(w.rec_hr).map(f64::round),
        }),
    }
}

fn near(a: f64, b: f64) -> bool {
    a > 0.0 && b > 0.0 && (a - b).abs() / b <= TOLERANCE
}

/// Je `c` podobný tréninku `t`? Stejný druh sportu; intervaly se stejnou stavbou, souvislé
/// běhy s podobnou vzdáleností.
fn similar(t: &Facts, c: &Facts) -> bool {
    if is_run(&t.sport) != is_run(&c.sport) || !is_run(&t.sport) && t.sport != c.sport {
        return false;
    }
    match (&t.work, &c.work) {
        (Some(a), Some(b)) => a.reps.abs_diff(b.reps) <= 2 && (near(b.rep_m, a.rep_m) || a.rep_m <= 0.0 && near(b.rep_s, a.rep_s)),
        (None, None) => near(c.dist, t.dist),
        _ => false,
    }
}

fn delta(v: Option<f64>, others: Vec<f64>) -> Option<f64> {
    Some(r1(v? - median(others)?))
}

/// Souhrn aktivity `id`; `None`, když aktivita není.
pub fn build(rt: &Runtime, id: &str) -> anyhow::Result<Option<ActSummary>> {
    let Some(df) = rt.store.read(&ACTIVITIES)? else { return Ok(None) };
    let (ids, d, ty) = (col_str(&df, "id"), col_str(&df, "date"), col_str(&df, "type"));
    let [dist, dur, hr, mhr, elev, te] = ["distance_m", "duration_s", "avg_hr", "max_hr", "elevation_m", "aerobic_te"].map(|c| col_f64(&df, c));
    let Some(ti) = ids.iter().position(|x| x == id) else { return Ok(None) };
    let Some(tdate) = date(&d[ti]) else { return Ok(None) };
    let from = tdate - Duration::weeks(WEEKS);
    let in_range = |i: usize| date(&d[i]).is_some_and(|x| x >= from && x <= tdate);
    let same_sport = |i: usize| ty[i] == ty[ti] || is_run(&ty[i]) && is_run(&ty[ti]);
    let picked: Vec<usize> = (0..df.height()).filter(|&i| i == ti || ids[i] != id && in_range(i) && same_sport(i)).collect();
    let wanted: std::collections::HashSet<&str> = picked.iter().map(|&i| ids[i].as_str()).collect();

    // kola vybraných aktivit
    let mut laps: HashMap<String, Vec<(i64, Lap)>> = HashMap::new();
    if let Some(l) = rt.store.read(&ACTIVITY_LAPS)? {
        let (aid, intensity) = (col_str(&l, "activity_id"), col_str(&l, "intensity"));
        let (ld, lt, lh) = (col_f64(&l, "distance_m"), col_f64(&l, "duration_s"), col_f64(&l, "avg_hr"));
        let no = l.column("lap").ok().and_then(|c| c.i64().ok().map(|c| c.into_iter().collect::<Vec<_>>())).unwrap_or_default();
        for i in 0..l.height() {
            if !wanted.contains(aid[i].as_str()) {
                continue;
            }
            let lap = Lap { dist: ld[i].unwrap_or(0.0), dur: lt[i].unwrap_or(0.0), hr: lh[i], intensity: intensity[i].to_uppercase() };
            laps.entry(aid[i].clone()).or_default().push((no.get(i).copied().flatten().unwrap_or(i as i64), lap));
        }
    }
    // RPE: zápis v aplikaci, jinak z hodinek; z tabulky trenéra ne (#325)
    let mut rpe: HashMap<String, f64> = HashMap::new();
    let grpe = col_f64(&df, "garmin_rpe");
    for &i in &picked {
        if let Some(v) = pos(grpe.get(i).copied().flatten()) {
            rpe.insert(ids[i].clone(), v);
        }
    }
    let mut runner = Runner { watch_feel: col_f64(&df, "garmin_feel").get(ti).copied().flatten().and_then(watch_feel_word), ..Default::default() };
    if let Some(f) = rt.store.read(&ACTIVITY_FEEL)? {
        let (aid, r, text) = (col_str(&f, "activity_id"), col_f64(&f, "rpe"), col_str(&f, "feeling"));
        let (he, pw, ch) = (col_str(&f, "health"), col_str(&f, "pain_where"), col_str(&f, "changed"));
        for i in 0..f.height() {
            if let Some(v) = pos(r[i]) {
                rpe.insert(aid[i].clone(), v);
            }
            if aid[i] == id {
                runner.note = Some(clean_text(&text[i], FEELING_MAX)).filter(|s| !s.is_empty());
                runner.health_issues = he[i].split(',').filter_map(|c| health_word(c.trim())).collect();
                runner.pain_where = Some(clean_text(&pw[i], 100)).filter(|s| !s.is_empty() && runner.health_issues.contains(&"pain"));
                runner.changed_because_of = changed_word(ch[i].trim());
            }
        }
    }
    let runner = (runner != Runner::default()).then_some(runner);

    // plán: položka propojená s aktivitou, jinak plán téhož dne
    let mut plan = None;
    if let Some(p) = rt.store.read(&PLAN_ENTRIES)? {
        let (pd, text, st, aid) = (col_str(&p, "date"), col_str(&p, "text"), col_str(&p, "status"), col_str(&p, "activity_id"));
        let linked = (0..p.height()).find(|&i| aid[i] == id);
        let same_day = || (0..p.height()).find(|&i| date(&pd[i]) == Some(tdate) && aid[i].is_empty() && !text[i].trim().is_empty() && !peaka_core::calendar::no_training(peaka_core::calendar::plan_kind(&text[i])));
        if let Some(i) = linked.or_else(same_day) {
            let km = plan_km(&text[i]);
            let done = dist[ti].filter(|v| *v > 0.0).map(|m| m / 1000.0);
            plan = Some(Plan {
                text: clean_text(&text[i], PLAN_TEXT_MAX),
                status: st[i].clone(),
                distance_km: km.map(|(lo, hi)| if lo == hi { format!("{hi}") } else { format!("{lo}-{hi}") }),
                distance_vs_plan: km.zip(done).map(|(k, d)| vs_plan(d, k)),
            });
        }
    }

    let facts = |i: usize| -> Option<Facts> {
        let mut ls = laps.get(&ids[i]).cloned().unwrap_or_default();
        ls.sort_by_key(|l| l.0);
        let ls: Vec<Lap> = ls.into_iter().map(|l| l.1).collect();
        let work = work_of(&ls);
        let drift = drift_of(&ls);
        Some(Facts {
            id: ids[i].clone(),
            date: date(&d[i])?,
            sport: ty[i].clone(),
            dist: dist[i].unwrap_or(0.0),
            dur: dur[i].unwrap_or(0.0),
            hr: hr[i],
            max_hr: mhr[i],
            elev: elev[i],
            te: te[i],
            rpe: rpe.get(&ids[i]).copied(),
            drift: if work.is_none() { drift.0 } else { None },
            slow: if work.is_none() { drift.1 } else { 0 },
            work,
        })
    };
    let Some(t) = facts(ti) else { return Ok(None) };
    let mut sims: Vec<Facts> = picked.iter().filter(|&&i| i != ti).filter_map(|&i| facts(i)).filter(|c| c.id != t.id && similar(&t, c)).collect();
    sims.sort_by_key(|a| std::cmp::Reverse(a.date));
    sims.truncate(MAX_SIMILAR);

    let comparison = (!sims.is_empty()).then(|| Comparison {
        similar_count: sims.len(),
        pace_s_vs_median: delta(pace(&t), sims.iter().filter_map(pace).collect()),
        hr_vs_median: delta(pos(t.hr), sims.iter().filter_map(|s| pos(s.hr)).collect()),
        efficiency_pct_vs_median: efficiency(&t).zip(median(sims.iter().filter_map(efficiency).collect())).map(|(e, m)| r1((e / m - 1.0) * 100.0)),
        work_pace_s_vs_median: delta(t.work.as_ref().map(|w| w.pace), sims.iter().filter_map(|s| s.work.as_ref().map(|w| w.pace)).collect()),
        work_hr_vs_median: delta(t.work.as_ref().and_then(|w| pos(w.hr)), sims.iter().filter_map(|s| s.work.as_ref().and_then(|w| pos(w.hr))).collect()),
        rpe_vs_median: delta(t.rpe, sims.iter().filter_map(|s| s.rpe).collect()),
    });

    Ok(Some(ActSummary {
        kind: if t.work.is_some() { "intervals" } else { "continuous" },
        activity: run_of(&t, None),
        runner,
        plan,
        day: day(rt, tdate)?,
        days_after: after(rt, tdate)?,
        athlete: peaka_core::athlete::resolve_at(rt, tdate)
            .map(|p| Athlete { max_hr: p.num("max_hr"), lt_hr: p.num("lt_hr"), lt_pace: p.num("lt_pace_s").map(clock) })
            .unwrap_or_default(),
        similar: sims.iter().map(|s| run_of(s, Some(tdate))).collect(),
        comparison,
    }))
}

/// Zdraví a check-in toho dne. Nemoc: rozhoduje check-in toho dne, bez něj ten předchozí.
fn day(rt: &Runtime, d: NaiveDate) -> anyhow::Result<Day> {
    let mut out = Day::default();
    if let Some(df) = rt.store.read(&HEALTH_DAILY)? {
        let dd = col_str(&df, "date");
        let [hrv, rhr, sleep, ready] = ["hrv_avg", "rhr", "sleep_s", "readiness"].map(|c| col_f64(&df, c));
        let (mut hrv_b, mut rhr_b) = (vec![], vec![]);
        for i in 0..df.height() {
            let Some(day) = date(&dd[i]) else { continue };
            if day == d {
                out.hrv = pos(hrv[i]).or(out.hrv);
                out.rhr = pos(rhr[i]).or(out.rhr);
                out.sleep_h = pos(sleep[i]).map(|s| r1(s / 3600.0)).or(out.sleep_h);
                out.readiness = pos(ready[i]).or(out.readiness);
            } else if day < d && day >= d - Duration::days(28) {
                hrv_b.extend(pos(hrv[i]));
                rhr_b.extend(pos(rhr[i]));
            }
        }
        let avg = |v: &[f64]| (!v.is_empty()).then(|| r1(v.iter().sum::<f64>() / v.len() as f64));
        (out.hrv_28d, out.rhr_28d) = (avg(&hrv_b), avg(&rhr_b));
    }
    if let Some(df) = rt.store.read(&WELLNESS)? {
        let dd = col_str(&df, "date");
        let sick = df.column("sick").ok().and_then(|c| c.i64().ok().map(|c| c.into_iter().collect::<Vec<_>>())).unwrap_or_default();
        let at = |x: NaiveDate| (0..df.height()).filter(|&i| date(&dd[i]) == Some(x)).map(|i| sick.get(i).copied().flatten().unwrap_or(0) == 1).reduce(|a, b| a || b);
        out.sick = at(d).or_else(|| at(d - Duration::days(1))).unwrap_or(false);
    }
    Ok(out)
}

/// Zdraví 1–2 dny po tréninku: nemoc, která přišla den potom, často vysvětlí horší trénink (#325).
fn after(rt: &Runtime, d: NaiveDate) -> anyhow::Result<Vec<After>> {
    let mut out: Vec<After> = (1..=2).map(|n| After { day: n, ..Default::default() }).collect();
    if let Some(df) = rt.store.read(&HEALTH_DAILY)? {
        let dd = col_str(&df, "date");
        let [hrv, rhr] = ["hrv_avg", "rhr"].map(|c| col_f64(&df, c));
        for (i, day) in dd.iter().enumerate() {
            if let Some(a) = date(day).and_then(|x| out.iter_mut().find(|a| d + Duration::days(a.day) == x)) {
                a.hrv = pos(hrv[i]).or(a.hrv);
                a.rhr = pos(rhr[i]).or(a.rhr);
            }
        }
    }
    let mut known = [false; 2];
    if let Some(df) = rt.store.read(&WELLNESS)? {
        let dd = col_str(&df, "date");
        let sick = df.column("sick").ok().and_then(|c| c.i64().ok().map(|c| c.into_iter().collect::<Vec<_>>())).unwrap_or_default();
        for (i, day) in dd.iter().enumerate() {
            if let Some(a) = date(day).and_then(|x| out.iter_mut().find(|a| d + Duration::days(a.day) == x)) {
                known[(a.day - 1) as usize] = true;
                a.sick |= sick.get(i).copied().flatten().unwrap_or(0) == 1;
            }
        }
    }
    Ok(out.into_iter().filter(|a| a.hrv.is_some() || a.rhr.is_some() || known[(a.day - 1) as usize]).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use peaka_core::store::Store;
    use polars::prelude::*;
    use std::sync::Arc;

    fn lap(dist: f64, dur: f64, hr: f64, i: &str) -> Lap {
        Lap { dist, dur, hr: Some(hr), intensity: i.into() }
    }

    #[test]
    fn useky_a_rozjezd() {
        let ls = vec![
            lap(2000.0, 720.0, 140.0, "WARMUP"),
            lap(1000.0, 300.0, 170.0, "INTERVAL"),
            lap(200.0, 120.0, 130.0, "RECOVERY"),
            lap(1000.0, 310.0, 172.0, "INTERVAL"),
            lap(200.0, 120.0, 132.0, "RECOVERY"),
            lap(1000.0, 290.0, 175.0, "INTERVAL"),
            lap(2000.0, 720.0, 145.0, "COOLDOWN"),
        ];
        let w = work_of(&ls).unwrap();
        assert_eq!((w.reps, w.rep_m, w.first, w.last), (3, 1000.0, 300.0, 290.0));
        // rovinky před sérií se do úseků nepočítají
        let mut with_strides = vec![lap(100.0, 20.0, 150.0, "INTERVAL"), lap(60.0, 45.0, 120.0, "RECOVERY"), lap(100.0, 21.0, 152.0, "INTERVAL")];
        with_strides.extend(ls.iter().cloned());
        assert_eq!(work_of(&with_strides).unwrap().reps, 3);
        assert!((w.pace - 300.0).abs() < 0.01 && w.cv > 2.0 && w.cv < 3.0);
        assert_eq!(w.rec_hr, Some(131.0));

        // souvislý běh: auto kola ACTIVE bez pauz → nejsou intervaly; druhá půlka víc tepu
        let cont: Vec<Lap> = (0..8).map(|k| lap(1000.0, 330.0, if k < 4 { 140.0 } else { 150.0 }, "ACTIVE")).collect();
        assert!(work_of(&cont).is_none());
        assert_eq!(drift_of(&cont), (Some(7.1), 0));
        // zastávka v kole (pomalé kolo) se z rozjezdu vynechá
        let mut stop = cont.clone();
        stop[6] = lap(1000.0, 600.0, 150.0, "ACTIVE");
        assert_eq!(drift_of(&stop), (Some(7.1), 1));
        // plánovaná vzdálenost z textu
        assert_eq!(plan_km("Volný běh 12-18km"), Some((12.0, 18.0)));
        assert_eq!(plan_km("Klus 10 km, pohodově"), Some((10.0, 10.0)));
        assert_eq!(plan_km("2 km rozklus, 6x1km, 2 km výklus"), None);
        assert_eq!(plan_km("Dlouhý běh 90 min"), None);
        assert_eq!(vs_plan(6.3, (12.0, 18.0)), "shorter");
        assert_eq!(vs_plan(11.0, (12.0, 18.0)), "as_planned");
    }

    fn rt(name: &str) -> (Arc<Runtime>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("peaka-ai-act-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        (Runtime::with_env(Store::open(&dir).unwrap(), vec![Arc::new(crate::AiAnalysis)], Box::new(|_| None)).unwrap(), dir)
    }

    #[test]
    fn podobne_treninky() {
        let (rt, dir) = rt("podobne");
        let acts = df!(
            "id" => ["a:1", "a:2", "a:3", "a:4", "a:5", "a:6"],
            "athlete_id" => [1i64; 6], "source" => ["a"; 6],
            "external_id" => ["1", "2", "3", "4", "5", "6"],
            "start" => ["2027-03-01T07:00:00", "2027-03-08T07:00:00", "2027-03-15T07:00:00", "2027-03-16T07:00:00", "2026-10-01T07:00:00", "2027-03-20T07:00:00"],
            "date" => ["2027-03-01", "2027-03-08", "2027-03-15", "2027-03-16", "2026-10-01", "2027-03-20"],
            "week" => [""; 6], "month" => [""; 6],
            "name" => ["Ranní běh"; 6],
            "type" => ["running", "running", "running", "cycling", "running", "running"],
            "distance_m" => [10000.0, 11000.0, 21000.0, 10000.0, 10000.0, 10200.0],
            "duration_s" => [3600.0, 3850.0, 7600.0, 1500.0, 3500.0, 3570.0],
            "avg_hr" => [150.0, 152.0, 155.0, 120.0, 150.0, 147.0],
            "max_hr" => [Some(165.0), None, None, None, None, Some(160.0)],
            "elevation_m" => [Some(50.0); 6], "kcal" => [None::<f64>; 6], "avg_speed" => [None::<f64>; 6],
            "aerobic_te" => [None::<f64>; 6], "vo2max" => [None::<f64>; 6]
        )
        .unwrap();
        rt.store.upsert(&ACTIVITIES, acts).unwrap();
        let feel = df!(
            "athlete_id" => [1i64, 1], "activity_id" => ["a:1", "a:6"], "rpe" => [5.0, 4.0], "feeling" => ["", "Dvě zastávky,\njinak pohoda"],
            "health" => ["", "stomach"], "pain_where" => ["", "lýtko"], "changed" => ["", "health"]
        )
        .unwrap();
        rt.store.upsert(&ACTIVITY_FEEL, feel).unwrap();
        let plan = df!("id" => ["p:1"], "athlete_id" => [1i64], "date" => ["2027-03-20"], "text" => ["Volný běh 12–18 km"], "status" => ["done"], "feeling" => ["z tabulky"]).unwrap();
        rt.store.upsert(&PLAN_ENTRIES, plan).unwrap();
        let well = df!("athlete_id" => [1i64], "source" => ["manual"], "date" => ["2027-03-21"], "sick" => [1i64]).unwrap();
        rt.store.upsert(&WELLNESS, well).unwrap();

        let s = build(&rt, "a:6").unwrap().unwrap();
        let _ = std::fs::remove_dir_all(dir);
        assert_eq!(s.kind, "continuous");
        let runner = s.runner.as_ref().unwrap();
        assert_eq!(runner.note.as_deref(), Some("Dvě zastávky, jinak pohoda"), "popis pocitu jde do modelu (#321)");
        assert_eq!(runner.health_issues, ["stomach or digestive problems"]);
        assert_eq!(runner.changed_because_of, Some("health issues"));
        assert_eq!(runner.pain_where, None, "místo bolesti jen u bolesti");
        // pocit z tabulky do modelu nejde, plán se porovná s uběhnutou délkou
        let plan = s.plan.as_ref().unwrap();
        assert_eq!((plan.distance_km.as_deref(), plan.distance_vs_plan), (Some("12-18"), Some("shorter")));
        assert!(!serde_json::to_string(&s).unwrap().contains("z tabulky"));
        // nemoc den po tréninku
        assert_eq!(s.days_after.len(), 1);
        assert_eq!((s.days_after[0].day, s.days_after[0].sick), (1, true));
        // 21 km je jiný trénink, kolo jiný sport, říjen mimo 12 týdnů
        assert_eq!(s.similar.iter().map(|r| r.date.as_str()).collect::<Vec<_>>(), ["2027-03-08", "2027-03-01"]);
        assert_eq!(s.similar[0].days_before, Some(12));
        assert_eq!(s.activity.pace.as_deref(), Some("5:50"));
        let c = s.comparison.unwrap();
        assert_eq!(c.similar_count, 2);
        // medián temp 6:00 a 5:50 = 5:55, tady 5:50
        assert_eq!(c.pace_s_vs_median, Some(-5.0));
        assert_eq!(c.hr_vs_median, Some(-4.0));
        assert!(c.efficiency_pct_vs_median.unwrap() > 4.0);
        assert_eq!(c.rpe_vs_median, Some(-1.0));
        let json = serde_json::to_string(&s.activity).unwrap();
        assert!(!json.contains("Ranní"), "název aktivity do modelu nejde");
    }
}
