//! Souhrn jednoho tréninku pro AI rozbor (#316): trénink proti podobným za posledních 12 týdnů.
//!
//! Do modelu jdou čísla a to, co běžec zapsal v aplikaci nebo do hodinek (#321, #325): RPE, pocit
//! z hodinek, zdravotní potíže, důvod úpravy a poznámka. Pocity z tabulky trenéra se neposílají.
//! Žádný název aktivity ani poloha. Porovnání (medián podobných, rozdíly, rozjezd tepu, rozptyl
//! úseků, délka proti plánu) spočítá Peaka; model z nich jen napíše text.
use chrono::{Duration, NaiveDate};
use peaka_core::{
    runtime::Runtime,
    schema::{ACTIVITIES, ACTIVITY_FEEL, ACTIVITY_LAPS, ACTIVITY_WEATHER, HEALTH_DAILY, PLAN_ENTRIES, WELLNESS},
    web::{col_f64, col_str},
};
use serde::Serialize;
use std::collections::HashMap;

/// Jak daleko do minulosti hledat podobné tréninky.
pub const WEEKS: i64 = 12;
const MAX_SIMILAR: usize = 8;
/// Tolerance délky (běhu nebo úseku) u podobných.
const TOLERANCE: f64 = 0.25;
/// O kolik musí být úsek při odhadu podle tempa rychlejší než obě sousední kola (jako web).
const GUESS_FASTER: f64 = 1.08;
const PLAN_TEXT_MAX: usize = 160;
/// Nejdelší popis pocitu, který se pošle.
const FEELING_MAX: usize = 600;
/// Kolo o tolik pomalejší než medián (zastávka, chůze) se do rozjezdu tepu nepočítá.
const SLOW_LAP: f64 = 1.25;
/// Víc kol se modelu neposílá (dlouhé běhy s autolapem po 200 m by souhrn nafoukly).
const MAX_LAPS: usize = 30;

/// Souhrn, který jde do modelu (a do náhledu „co se poslalo“).
#[derive(Debug, Serialize, PartialEq)]
pub struct ActSummary {
    /// `intervals` (úseky s pauzami z hodinek) nebo `continuous`
    pub kind: &'static str,
    pub activity: Run,
    /// denní doba a počasí během tréninku (#329)
    pub conditions: Conditions,
    /// profil trati z výškového profilu (#329)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub course: Option<Course>,
    /// průběh po kolech (nejvýš 30), ať model vidí zastávky, kopce a vývoj tempa a tepu
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub laps: Vec<LapOut>,
    /// zátěž před tréninkem (#329)
    pub before: Before,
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
    /// průměrná kadence (kroky za minutu)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cadence: Option<f64>,
    /// zóna průměrného tepu (Z1–Z5) podle zón platných ten den (#329)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avg_hr_zone: Option<String>,
    /// podíl času v zónách Z1–Z5 v % z časové řady tepu (jen u rozebíraného tréninku)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zone_pct: Option<[f64; 5]>,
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
    /// zóna průměrného tepu v úsecích a v pauzách
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hr_zone: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recovery_hr_zone: Option<String>,
    /// `watch` = úseky a pauzy označily hodinky, `pace` = odhad podle tempa kol
    pub source: &'static str,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Plan {
    /// text plánu od trenérky
    pub text: String,
    pub status: String,
    /// typ tréninku vyčtený z textu plánu (#333): fartlek, intervals, tempo, hills, easy, long, race
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<&'static str>,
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
pub struct Conditions {
    /// místní čas startu HH:MM
    pub start_time: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weather: Option<Weather>,
}

/// Počasí z Garminu (nejbližší meteostanice), ne teplota z hodinek na zápěstí.
#[derive(Debug, Default, Serialize, PartialEq)]
pub struct Weather {
    pub temp_c: Option<f64>,
    pub feels_like_c: Option<f64>,
    pub dew_point_c: Option<f64>,
    pub humidity_pct: Option<f64>,
    pub wind_kmh: Option<f64>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub conditions: String,
}

#[derive(Debug, Default, Serialize, PartialEq)]
pub struct Course {
    pub gain_m: f64,
    pub loss_m: f64,
    /// nastoupané metry na km
    pub gain_per_km: f64,
    /// nastoupáno v první a druhé půlce vzdálenosti (vysvětlí rozjezd tepu)
    pub gain_first_half_m: f64,
    pub gain_second_half_m: f64,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct LapOut {
    pub lap: usize,
    pub km: f64,
    pub pace: Option<String>,
    pub hr: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub elev_gain_m: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cadence: Option<f64>,
    /// typ kola z hodinek (warmup, interval, recovery, cooldown, active)
    #[serde(skip_serializing_if = "String::is_empty")]
    pub kind: String,
}

/// Zátěž před tréninkem.
#[derive(Debug, Default, Serialize, PartialEq)]
pub struct Before {
    /// tréninky (všechny sporty) za 7 dní před tréninkem
    pub workouts_7d: usize,
    pub run_km_7d: f64,
    pub hours_7d: f64,
    /// dny od posledního tréninku
    #[serde(skip_serializing_if = "Option::is_none")]
    pub days_since_last: Option<i64>,
    /// trénink den předtím, např. „running 12.1 km 1:05:00“
    #[serde(skip_serializing_if = "Option::is_none")]
    pub day_before: Option<String>,
    /// akutní a chronická zátěž z Garminu (training load) a jejich poměr
    #[serde(skip_serializing_if = "Option::is_none")]
    pub acute_load: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chronic_load: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub acute_chronic_ratio: Option<f64>,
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

/// Typ tréninku z textu plánu podle klíčových slov (česky i anglicky). Kvalitní trénink
/// (fartlek, intervaly, tempo, kopce, závod) má vyšší tep schválně (#333).
pub fn session_of(text: &str) -> Option<&'static str> {
    let t = text.to_lowercase();
    let has = |ws: &[&str]| ws.iter().any(|w| t.contains(w));
    [
        ("race", &["závod", "race", "parkrun"][..]),
        ("fartlek", &["fartlek"]),
        ("hills", &["kopc", "kopec", "hill"]),
        ("intervals", &["interval", "úsek", "useky", "úseky", "opakov", "rovink", "x 1 km", "x1km", "x 400", "x400", "x 200", "x 800"]),
        ("tempo", &["tempo", "tempový", "tempovy", "threshold", "prah"]),
        ("long", &["dlouh", "long"]),
        ("easy", &["volný", "volny", "klus", "lehk", "regener", "easy", "aerob"]),
    ]
    .into_iter()
    .find(|(_, ws)| has(ws))
    .map(|(k, _)| k)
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
    /// skóre spánku 0–100, body battery ráno (max. toho dne) a průměrný stres den předtím
    pub sleep_score: Option<f64>,
    pub body_battery: Option<f64>,
    pub stress_day_before: Option<f64>,
    pub sick: bool,
}

#[derive(Debug, Default, Serialize, PartialEq)]
pub struct Athlete {
    pub max_hr: Option<f64>,
    pub lt_hr: Option<f64>,
    pub lt_pace: Option<String>,
    /// tepové zóny platné ten den, např. „Z2 128-142“ (#329)
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hr_zones: Vec<String>,
    /// původ zón: `test` (laktátový test), `garmin` (nastavení Garminu), `percent` (z max. tepu)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hr_zones_from: Option<&'static str>,
}

fn zone_name(bounds: &[(f64, Option<f64>)], hr: Option<f64>) -> Option<String> {
    if bounds.is_empty() {
        return None;
    }
    Some(peaka_core::zones::zone_of(bounds, pos(hr)?).map_or_else(|| "below Z1".into(), |z| format!("Z{}", z + 1)))
}

fn zone_labels(bounds: &[(f64, Option<f64>)]) -> Vec<String> {
    bounds
        .iter()
        .enumerate()
        // horní mez = začátek další zóny − 1 (zóna platí od své spodní hranice), u Z5 max. tep
        .map(|(i, (lo, hi))| match bounds.get(i + 1).map(|b| b.0 - 1.0).or(*hi) {
            Some(hi) => format!("Z{} {lo:.0}-{hi:.0}", i + 1),
            None => format!("Z{} {lo:.0}+", i + 1),
        })
        .collect()
}

/// Podíl času v zónách z uložené časové řady aktivity; `None`, když řada nebo tep chybí.
fn zone_pct(rt: &Runtime, id: &str, bounds: &[(f64, Option<f64>)]) -> Option<[f64; 5]> {
    let st = rt.store.read_stream(id).ok()??;
    let st = st.sort(["t"], Default::default()).ok()?;
    let sec = peaka_core::zones::seconds(&col_f64(&st, "t"), &col_f64(&st, "hr"), bounds);
    let total: f64 = sec.iter().sum();
    (total >= 60.0).then(|| sec.map(|v| (v / total * 100.0).round()))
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
    elev: Option<f64>,
    cad: Option<f64>,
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
    source: &'static str,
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
    cad: Option<f64>,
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
    let labeled = laps.iter().any(|l| matches!(l.intensity.as_str(), "RECOVERY" | "REST"));
    if !labeled {
        return guess_work(laps);
    }
    let all: Vec<&Lap> = laps.iter().filter(|l| matches!(l.intensity.as_str(), "INTERVAL" | "ACTIVE") && l.dist > 0.0 && l.dur > 0.0).collect();
    let work: Vec<&Lap> = all
        .iter()
        .map(|a| all.iter().copied().filter(|b| near(b.dist, a.dist)).collect::<Vec<&Lap>>())
        .max_by(|x, y| x.iter().map(|l| l.dur).sum::<f64>().total_cmp(&y.iter().map(|l| l.dur).sum::<f64>()))
        .unwrap_or_default();
    let rec: Vec<&Lap> = laps.iter().filter(|l| matches!(l.intensity.as_str(), "RECOVERY" | "REST")).collect();
    work_raw(&work, &rec, "watch")
}

/// Úseky bez označení pauz od hodinek (fartlek, ručně mačkaná kola): úsek je kolo aspoň o 8 %
/// rychlejší než obě sousední, rozklus a výklus nikdy (stejně jako web, #158); pauzy jsou kola
/// mezi prvním a posledním úsekem. Aspoň tři úseky podobné délky nebo trvání, ať se kopec
/// dolů na souvislém běhu nebere jako interval (#333).
fn guess_work(laps: &[Lap]) -> Option<WorkRaw> {
    let ok: Vec<&Lap> = laps.iter().filter(|l| l.dist > 0.0 && l.dur > 0.0).collect();
    let sp: Vec<f64> = ok.iter().map(|l| l.dist / l.dur).collect();
    let idx: Vec<usize> = (1..ok.len().saturating_sub(1)).filter(|&i| sp[i] >= GUESS_FASTER * sp[i - 1].max(sp[i + 1])).collect();
    let (Some(&a), Some(&b)) = (idx.first(), idx.last()) else { return None };
    let work: Vec<&Lap> = idx.iter().map(|&i| ok[i]).collect();
    let rec: Vec<&Lap> = (a..=b).filter(|i| !idx.contains(i)).map(|i| ok[i]).collect();
    let alike = |f: fn(&Lap) -> f64| work.iter().all(|l| near(f(l), median(work.iter().map(|w| f(w)).collect()).unwrap_or(0.0)));
    if work.len() < 3 || !(alike(|l| l.dist) || alike(|l| l.dur)) {
        return None;
    }
    work_raw(&work, &rec, "pace")
}

fn work_raw(work: &[&Lap], rec: &[&Lap], source: &'static str) -> Option<WorkRaw> {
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
        hr: weighted(work, |l| l.hr),
        cv: if mean > 0.0 { sd / mean * 100.0 } else { 0.0 },
        first: paces[0],
        last: *paces.last()?,
        rec_hr: weighted(rec, |l| l.hr),
        source,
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
        cadence: f.cad,
        avg_hr_zone: None,
        zone_pct: None,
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
            hr_zone: None,
            recovery_hr_zone: None,
            source: w.source,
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
        let (le, lc) = (col_f64(&l, "elevation_m"), col_f64(&l, "avg_cadence"));
        let no = l.column("lap").ok().and_then(|c| c.i64().ok().map(|c| c.into_iter().collect::<Vec<_>>())).unwrap_or_default();
        for i in 0..l.height() {
            if !wanted.contains(aid[i].as_str()) {
                continue;
            }
            let lap = Lap { dist: ld[i].unwrap_or(0.0), dur: lt[i].unwrap_or(0.0), hr: lh[i], intensity: intensity[i].to_uppercase(), elev: le[i], cad: lc[i] };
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
                session: session_of(&text[i]),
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
            cad: weighted(&ls.iter().collect::<Vec<_>>(), |l| pos(l.cad)).map(f64::round),
            drift: if work.is_none() { drift.0 } else { None },
            slow: if work.is_none() { drift.1 } else { 0 },
            work,
        })
    };
    let Some(t) = facts(ti) else { return Ok(None) };
    let lap_out = {
        let mut ls = laps.get(id).cloned().unwrap_or_default();
        ls.sort_by_key(|l| l.0);
        if ls.len() > MAX_LAPS {
            vec![]
        } else {
            ls.iter()
                .enumerate()
                .filter(|(_, (_, l))| l.dist > 0.0 || l.dur > 0.0)
                .map(|(n, (_, l))| LapOut {
                    lap: n + 1,
                    km: r2(l.dist / 1000.0),
                    pace: (l.dist > 0.0 && l.dur > 0.0 && is_run(&t.sport)).then(|| clock(l.dur / l.dist * 1000.0)),
                    hr: pos(l.hr).map(f64::round),
                    elev_gain_m: l.elev.filter(|v| v.is_finite()).map(f64::round),
                    cadence: pos(l.cad).map(f64::round),
                    kind: l.intensity.to_lowercase(),
                })
                .collect()
        }
    };
    let start_time = col_str(&df, "start").get(ti).and_then(|s| s.get(11..16)).unwrap_or("").to_string();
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

    // tepové zóny platné v den tréninku i u podobných (#329)
    let timeline = peaka_core::zones::Timeline::load(rt);
    let zt = timeline.zones(&tdate.to_string());
    let mut activity = run_of(&t, None);
    activity.avg_hr_zone = zone_name(&zt.bounds, t.hr);
    activity.zone_pct = zone_pct(rt, id, &zt.bounds);
    if let Some(w) = activity.work.as_mut() {
        w.hr_zone = zone_name(&zt.bounds, w.avg_hr);
        w.recovery_hr_zone = zone_name(&zt.bounds, w.recovery_hr);
    }
    let similar = sims
        .iter()
        .map(|s| {
            let mut r = run_of(s, Some(tdate));
            r.avg_hr_zone = zone_name(&timeline.zones(&s.date.to_string()).bounds, s.hr);
            r
        })
        .collect();

    Ok(Some(ActSummary {
        kind: if t.work.is_some() { "intervals" } else { "continuous" },
        activity,
        conditions: Conditions { start_time, weather: weather(rt, id)? },
        course: course(rt, id),
        laps: lap_out,
        before: before(rt, &df, ti, tdate),
        runner,
        plan,
        day: day(rt, tdate)?,
        days_after: after(rt, tdate)?,
        athlete: peaka_core::athlete::resolve_at(rt, tdate)
            .map(|p| Athlete { max_hr: p.num("max_hr"), lt_hr: p.num("lt_hr"), lt_pace: p.num("lt_pace_s").map(clock), ..Default::default() })
            .map(|a| Athlete { hr_zones: zone_labels(&zt.bounds), hr_zones_from: (!zt.bounds.is_empty()).then_some(zt.kind), ..a })
            .unwrap_or_else(|_| Athlete { hr_zones: zone_labels(&zt.bounds), hr_zones_from: (!zt.bounds.is_empty()).then_some(zt.kind), ..Default::default() }),
        similar,
        comparison,
    }))
}

/// Zdraví a check-in toho dne. Nemoc: rozhoduje check-in toho dne, bez něj ten předchozí.
fn day(rt: &Runtime, d: NaiveDate) -> anyhow::Result<Day> {
    let mut out = Day::default();
    if let Some(df) = rt.store.read(&HEALTH_DAILY)? {
        let dd = col_str(&df, "date");
        let [hrv, rhr, sleep, ready] = ["hrv_avg", "rhr", "sleep_s", "readiness"].map(|c| col_f64(&df, c));
        let [ss, bb, stress] = ["sleep_score", "bb_max", "stress_avg"].map(|c| col_f64(&df, c));
        let (mut hrv_b, mut rhr_b) = (vec![], vec![]);
        for i in 0..df.height() {
            let Some(day) = date(&dd[i]) else { continue };
            if day == d {
                out.hrv = pos(hrv[i]).or(out.hrv);
                out.rhr = pos(rhr[i]).or(out.rhr);
                out.sleep_h = pos(sleep[i]).map(|s| r1(s / 3600.0)).or(out.sleep_h);
                out.readiness = pos(ready[i]).or(out.readiness);
                out.sleep_score = pos(ss[i]).or(out.sleep_score);
                out.body_battery = pos(bb[i]).or(out.body_battery);
            } else if day == d - Duration::days(1) {
                out.stress_day_before = pos(stress[i]).or(out.stress_day_before);
                hrv_b.extend(pos(hrv[i]));
                rhr_b.extend(pos(rhr[i]));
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

/// Počasí u aktivity z tabulky `activity_weather` (#329).
fn weather(rt: &Runtime, id: &str) -> anyhow::Result<Option<Weather>> {
    let Some(w) = rt.store.read(&ACTIVITY_WEATHER)? else { return Ok(None) };
    let Some(i) = col_str(&w, "activity_id").iter().position(|x| x == id) else { return Ok(None) };
    let g = |c: &str| col_f64(&w, c).get(i).copied().flatten().filter(|v| v.is_finite());
    let out = Weather {
        temp_c: g("temp_c"),
        feels_like_c: g("feels_c"),
        dew_point_c: g("dew_c"),
        humidity_pct: g("humidity"),
        wind_kmh: g("wind_kmh"),
        conditions: clean_text(col_str(&w, "conditions").get(i).map_or("", |s| s.as_str()), 40),
    };
    Ok(out.temp_c.is_some().then_some(out))
}

/// Profil trati z výškového profilu časové řady: stoupání a klesání (vyhlazené, ať šum GPS
/// a barometru nenafoukne součet) a stoupání v první a druhé půlce vzdálenosti.
fn course(rt: &Runtime, id: &str) -> Option<Course> {
    let st = rt.store.read_stream(id).ok()??.sort(["t"], Default::default()).ok()?;
    let (ele, dist) = (col_f64(&st, "elevation"), col_f64(&st, "distance_m"));
    let pts: Vec<(f64, f64)> = ele.iter().zip(&dist).filter_map(|(e, d)| Some((d.filter(|v| v.is_finite())?, e.filter(|v| v.is_finite())?))).collect();
    if pts.len() < 10 {
        return None;
    }
    let total = pts.last()?.0 - pts[0].0;
    if total < 500.0 {
        return None;
    }
    // klouzavý průměr přes 9 bodů, pak stoupání s prahem 1 m (hystereze)
    let k = 4;
    let smooth: Vec<(f64, f64)> = (0..pts.len())
        .map(|i| {
            let (a, b) = (i.saturating_sub(k), (i + k + 1).min(pts.len()));
            (pts[i].0, pts[a..b].iter().map(|p| p.1).sum::<f64>() / (b - a) as f64)
        })
        .collect();
    let half = pts[0].0 + total / 2.0;
    let (mut gain, mut loss, mut g1, mut g2) = (0.0, 0.0, 0.0, 0.0);
    let mut base = smooth[0].1;
    for &(d, e) in &smooth[1..] {
        let diff = e - base;
        if diff >= 1.0 {
            gain += diff;
            if d <= half {
                g1 += diff
            } else {
                g2 += diff
            }
            base = e;
        } else if diff <= -1.0 {
            loss -= diff;
            base = e;
        }
    }
    Some(Course {
        gain_m: gain.round(),
        loss_m: loss.round(),
        gain_per_km: r1(gain / (total / 1000.0)),
        gain_first_half_m: g1.round(),
        gain_second_half_m: g2.round(),
    })
}

/// Zátěž za 7 dní před tréninkem, předchozí trénink a training load z Garminu.
fn before(rt: &Runtime, df: &polars::prelude::DataFrame, ti: usize, tdate: NaiveDate) -> Before {
    let (d, ty, start) = (col_str(df, "date"), col_str(df, "type"), col_str(df, "start"));
    let (dist, dur) = (col_f64(df, "distance_m"), col_f64(df, "duration_s"));
    let tstart = start.get(ti).cloned().unwrap_or_default();
    let mut out = Before::default();
    let mut last: Option<NaiveDate> = None;
    let mut prev: Vec<String> = vec![];
    for i in 0..df.height() {
        let Some(day) = date(&d[i]) else { continue };
        // dřív než rozebíraný trénink (stejný den jen s dřívějším startem)
        if i == ti || day > tdate || day == tdate && start[i] >= tstart {
            continue;
        }
        if day >= tdate - Duration::days(7) {
            out.workouts_7d += 1;
            out.hours_7d += dur[i].unwrap_or(0.0) / 3600.0;
            if is_run(&ty[i]) {
                out.run_km_7d += dist[i].unwrap_or(0.0) / 1000.0;
            }
        }
        if day == tdate - Duration::days(1) {
            prev.push(format!("{} {:.1} km {}", ty[i], dist[i].unwrap_or(0.0) / 1000.0, clock(dur[i].unwrap_or(0.0))));
        }
        last = last.max(Some(day));
    }
    out.run_km_7d = r1(out.run_km_7d);
    out.hours_7d = r1(out.hours_7d);
    out.days_since_last = last.map(|l| (tdate - l).num_days());
    out.day_before = (!prev.is_empty()).then(|| prev.join(", "));
    if let Ok(Some(h)) = rt.store.read(&HEALTH_DAILY) {
        let hd = col_str(&h, "date");
        let (a, c) = (col_f64(&h, "load_acute"), col_f64(&h, "load_chronic"));
        // poslední známá hodnota do dne tréninku
        if let Some(i) = (0..h.height()).filter(|&i| date(&hd[i]).is_some_and(|x| x <= tdate && x >= tdate - Duration::days(3)) && pos(a[i]).is_some()).max_by_key(|&i| hd[i].clone()) {
            out.acute_load = pos(a[i]).map(f64::round);
            out.chronic_load = pos(c[i]).map(f64::round);
            out.acute_chronic_ratio = out.acute_load.zip(out.chronic_load).filter(|(_, c)| *c > 0.0).map(|(a, c)| r2(a / c));
        }
    }
    out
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
        Lap { dist, dur, hr: Some(hr), intensity: i.into(), elev: None, cad: None }
    }

    #[test]
    fn typ_treninku_z_planu() {
        assert_eq!(session_of("Fartlek 8× 3 min v tempu / 2 min klus"), Some("fartlek"));
        assert_eq!(session_of("Rozklus 2 km, 6x 1 km v tempu 4:50, pauza 2 min"), Some("intervals"));
        assert_eq!(session_of("Tempový běh 6 km"), Some("tempo"));
        assert_eq!(session_of("Volný běh 10 km"), Some("easy"));
        assert_eq!(session_of("Dlouhý běh 18 km"), Some("long"));
        assert_eq!(session_of("Volno"), None);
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
        // fartlek bez označených pauz (#333): rozklus, 6× 3 min rychle / 2 min klus, výklus
        let mut fart = vec![lap(2000.0, 780.0, 138.0, "ACTIVE")];
        for k in 0..6 {
            fart.push(lap(545.0, 180.0, 152.0, "ACTIVE"));
            if k < 5 {
                fart.push(lap(300.0, 120.0, 140.0, "ACTIVE"));
            }
        }
        fart.push(lap(1500.0, 590.0, 139.0, "ACTIVE"));
        let w = work_of(&fart).unwrap();
        assert_eq!((w.reps, w.source, w.rec_hr.map(f64::round)), (6, "pace", Some(140.0)));
        // souvislý běh s jedním rychlejším kilometrem z kopce není fartlek
        let mut downhill = cont.clone();
        downhill[3] = lap(1000.0, 290.0, 140.0, "ACTIVE");
        assert!(work_of(&downhill).is_none());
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
        // tepové zóny (#329)
        let b = vec![(110.0, Some(127.0)), (128.0, Some(142.0)), (143.0, Some(155.0)), (156.0, Some(167.0)), (168.0, None)];
        assert_eq!(zone_labels(&b), ["Z1 110-127", "Z2 128-142", "Z3 143-155", "Z4 156-167", "Z5 168+"]);
        let touching = vec![(89.0, Some(107.0)), (107.0, Some(125.0)), (125.0, Some(142.0)), (142.0, Some(160.0)), (160.0, Some(178.0))];
        assert_eq!(zone_labels(&touching), ["Z1 89-106", "Z2 107-124", "Z3 125-141", "Z4 142-159", "Z5 160-178"]);
        assert_eq!(zone_name(&b, Some(140.0)).as_deref(), Some("Z2"));
        assert_eq!(zone_name(&b, Some(100.0)).as_deref(), Some("below Z1"));
        assert_eq!(zone_name(&[], Some(140.0)), None);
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

        // časová řada: 10 km, první půlka rovina, druhá stoupá 60 m (#329); tep v Z2
        let n = 1001usize;
        let t: Vec<f64> = (0..n).map(|i| i as f64 * 3.57).collect();
        let dist: Vec<f64> = (0..n).map(|i| i as f64 * 10.2).collect();
        let ele: Vec<f64> = (0..n).map(|i| if i < 500 { 200.0 } else { 200.0 + (i - 500) as f64 * 0.12 }).collect();
        let st = df!("athlete_id" => vec![1i64; n], "activity_id" => vec!["a:6"; n], "t" => t, "hr" => vec![Some(140.0); n],
            "speed" => vec![Some(2.85); n], "elevation" => ele, "cadence" => vec![Some(166.0); n], "distance_m" => dist).unwrap();
        rt.store.write_stream("a:6", st).unwrap();
        let w = df!("athlete_id" => [1i64], "activity_id" => ["a:6"], "temp_c" => [Some(24.5)], "feels_c" => [Some(26.0)],
            "dew_c" => [Some(15.0)], "humidity" => [Some(70.0)], "wind_kmh" => [Some(8.0)], "conditions" => ["Fair"]).unwrap();
        rt.store.upsert(&ACTIVITY_WEATHER, w).unwrap();
        let h = df!("athlete_id" => [1i64, 1], "source" => ["g", "g"], "date" => ["2027-03-19", "2027-03-20"],
            "load_acute" => [Some(300.0), Some(420.0)], "load_chronic" => [Some(350.0), Some(350.0)], "sleep_score" => [None, Some(81.0)],
            "bb_max" => [None, Some(76.0)], "stress_avg" => [Some(35.0), None]).unwrap();
        rt.store.upsert(&HEALTH_DAILY, h).unwrap();

        let s = build(&rt, "a:6").unwrap().unwrap();
        // podmínky, trať, zátěž před tréninkem, zóny
        assert_eq!(s.conditions.start_time, "07:00");
        assert_eq!(s.conditions.weather.as_ref().map(|w| (w.temp_c, w.humidity_pct)), Some((Some(24.5), Some(70.0))));
        let c = s.course.as_ref().unwrap();
        assert!(c.gain_first_half_m < 3.0 && (55.0..=62.0).contains(&c.gain_second_half_m), "{c:?}");
        assert_eq!(s.before.workouts_7d, 2, "kolo 16. 3. a běh 15. 3.: {:?}", s.before);
        assert_eq!((s.before.days_since_last, s.before.acute_chronic_ratio), (Some(4), Some(1.2)));
        assert_eq!((s.day.sleep_score, s.day.body_battery, s.day.stress_day_before), (Some(81.0), Some(76.0), Some(35.0)));
        assert_eq!(s.activity.zone_pct.map(|z| z.iter().sum::<f64>()), Some(100.0));
        let _ = std::fs::remove_dir_all(dir);
        assert_eq!(s.kind, "continuous");
        // zóny z max. tepu (nejvyšší naměřený), u rozebíraného i podobných
        assert_eq!(s.athlete.hr_zones.len(), 5, "{:?}", s.athlete);
        assert!(s.activity.avg_hr_zone.is_some() && s.similar.iter().all(|r| r.avg_hr_zone.is_some()));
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
