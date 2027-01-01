//! Předpověď výdeje na příští dny podle plánu (#343).
//!
//! Den = BMR, pohyb mimo trénink (medián z dní s hodinkami celý den, zvlášť všední dny a víkend),
//! plánované tréninky a termický efekt jídla. Běh podle plánovaných km (převedený trénink, jinak
//! km v textu, jinak medián posledních běhů); ostatní sporty podle minut a kcal/min z podobných
//! minulých aktivit.
use crate::{is_run, run_kcal, Act, Body, Day, TEF};
use chrono::{Datelike, NaiveDate, Weekday};
use serde::Serialize;

/// Plánovaný trénink jednoho dne.
#[derive(Debug, Clone, PartialEq)]
pub struct Planned {
    pub text: String,
    /// `running`, `cycling`, `swimming`, `strength`, `walking`, `other` (podle textu plánu)
    pub kind: &'static str,
    pub km: Option<f64>,
    pub min: Option<f64>,
}

/// Základ z historie.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Baseline {
    /// medián pohybu mimo trénink ve všední den a o víkendu (kcal, po srážce)
    pub neat_weekday: Option<f64>,
    pub neat_weekend: Option<f64>,
    pub days: usize,
    /// medián délky běhu v km (když plán km neříká)
    pub run_km: Option<f64>,
    /// medián tempa běhů v s/km (běh zadaný minutami)
    pub run_pace: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PlanKcal {
    pub text: String,
    pub kind: &'static str,
    pub kcal: f64,
    /// jak se spočítal: `km` (podle plánovaných km), `typical` (typický běh), `minutes`, `typical_min`
    pub basis: &'static str,
    pub km: Option<f64>,
    pub min: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Forecast {
    pub date: String,
    pub bmr: Option<f64>,
    pub neat: Option<f64>,
    pub exercise: f64,
    pub total: Option<f64>,
    pub plans: Vec<PlanKcal>,
}

fn median(mut v: Vec<f64>) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    let n = v.len();
    Some(if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 })
}

pub fn weekend(d: NaiveDate) -> bool {
    matches!(d.weekday(), Weekday::Sat | Weekday::Sun)
}

/// Základ z posledních dní: medián pohybu mimo trénink (jen dny s hodinkami celý den), typický běh.
pub fn baseline(days: &[Day], acts: &[Act]) -> Baseline {
    let pick = |we: bool| {
        median(days.iter().filter(|d| d.full_day && NaiveDate::parse_from_str(&d.date, "%Y-%m-%d").is_ok_and(|x| weekend(x) == we)).filter_map(|d| d.neat).collect())
    };
    let (wd, we) = (pick(false), pick(true));
    Baseline {
        neat_weekday: wd.or(we),
        neat_weekend: we.or(wd),
        days: days.iter().filter(|d| d.full_day && d.neat.is_some()).count(),
        run_km: median(acts.iter().filter(|a| is_run(&a.sport) && a.dist_m > 500.0).map(|a| a.dist_m / 1000.0).collect()).map(|k| (k * 10.0).round() / 10.0),
        run_pace: median(acts.iter().filter(|a| is_run(&a.sport) && a.dist_m > 500.0 && a.dur_s > 0.0).map(|a| a.dur_s / (a.dist_m / 1000.0)).collect()).map(f64::round),
    }
}

/// Skupina typu aktivity (stejná jako skupiny plánu v jádře).
pub fn act_kind(sport: &str) -> &'static str {
    match sport {
        t if t.contains("running") => "running",
        t if t.contains("cycling") || t.contains("biking") => "cycling",
        t if t.contains("swim") => "swimming",
        t if t.contains("strength") => "strength",
        "walking" | "hiking" => "walking",
        _ => "other",
    }
}

/// Aktivní kcal za minutu podle minulých aktivit stejné skupiny (po srážce); medián.
pub fn kcal_per_min(acts: &[Act], kind: &str, bmr_per_day: f64, keep: f64) -> Option<(f64, f64)> {
    let v: Vec<(f64, f64)> = acts
        .iter()
        .filter(|a| act_kind(&a.sport) == kind && a.dur_s > 300.0)
        .filter_map(|a| a.kcal.map(|k| (((k - bmr_per_day / 86_400.0 * a.dur_s).max(0.0) * keep) / (a.dur_s / 60.0), a.dur_s / 60.0)))
        .collect();
    Some((median(v.iter().map(|x| x.0).collect())?, median(v.iter().map(|x| x.1).collect())?))
}

/// Výchozí aktivní kcal/min na kg, když pro sport chybí historie (zhruba MET − 1, Compendium 2024).
fn default_per_min(kind: &str, kg: f64) -> f64 {
    let met: f64 = match kind {
        "cycling" => 7.0,
        "swimming" => 7.0,
        "strength" => 4.5,
        "walking" => 3.5,
        _ => 5.0,
    };
    (met - 1.0) * kg / 60.0
}

/// Kilometry z textu plánu: „Volný běh 12-18km“ → 15, „Klus 10 km“ → 10; víc čísel s km = nejisté.
pub fn text_km(text: &str) -> Option<f64> {
    let t = text.to_lowercase().replace(',', ".");
    let mut found = vec![];
    let b = t.as_bytes();
    let mut i = 0;
    while let Some(p) = t[i..].find("km") {
        let end = i + p;
        let mut s = end;
        while s > 0 && b[s - 1] == b' ' {
            s -= 1;
        }
        let num_end = s;
        while s > 0 && (b[s - 1].is_ascii_digit() || b[s - 1] == b'.' || b[s - 1] == b'-' || b[s - 1] == b' ') {
            s -= 1;
        }
        // začátek čísla (desetinná čárka už je tečka, tečka za větou se nepočítá)
        let part = t[s..num_end].trim_start_matches(|c: char| !c.is_ascii_digit()).trim();
        // „6x1km“ jsou úseky, ne celková délka
        if !part.is_empty() && !(s > 0 && b[s - 1] == b'x') {
            let nums: Vec<f64> = part.split('-').filter_map(|x| x.trim().parse::<f64>().ok()).collect();
            if !nums.is_empty() {
                found.push(nums.iter().sum::<f64>() / nums.len() as f64);
            }
        }
        i = end + 2;
    }
    (found.len() == 1).then(|| found[0]).filter(|k| *k > 0.0 && *k < 200.0)
}

/// Minuty z textu plánu („posilovna 45 min“, „kolo 1,5 h“); víc údajů = nejdelší (celek, ne úseky).
pub fn text_min(text: &str) -> Option<f64> {
    let t = text.to_lowercase().replace(',', ".");
    let words: Vec<&str> = t.split(|c: char| c.is_whitespace()).filter(|w| !w.is_empty()).collect();
    let mut found = vec![];
    for (i, w) in words.iter().enumerate() {
        let (n, unit) = match w.find(|c: char| c.is_alphabetic()) {
            Some(p) if p > 0 => (&w[..p], &w[p..]),
            _ => (*w, words.get(i + 1).copied().unwrap_or("")),
        };
        let Ok(n) = n.parse::<f64>() else { continue };
        if unit.starts_with("min") {
            found.push(n);
        } else if unit == "h" || unit.starts_with("hod") {
            found.push(n * 60.0);
        }
    }
    found.into_iter().filter(|m| *m > 0.0 && *m < 600.0).reduce(f64::max)
}

/// Výdej plánovaného tréninku. `keep` = 1 − srážka.
pub fn plan_kcal(p: &Planned, kg: Option<f64>, base: &Baseline, acts: &[Act], bmr_per_day: f64, keep: f64) -> PlanKcal {
    let out = |kcal: f64, basis, km, min| PlanKcal { text: p.text.clone(), kind: p.kind, kcal: kcal.round(), basis, km, min };
    if p.kind == "running" {
        if let Some(kg) = kg {
            // minuty v textu („Střídavý běh 50min“) podle obvyklého tempa, když dávají víc než převedené úseky
            let by_min = base.run_pace.zip(text_min(&p.text)).map(|(pace, m)| (m * 60.0 / pace * 10.0).round() / 10.0);
            let km = match (p.km.or_else(|| text_km(&p.text)), by_min) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            };
            if let Some(km) = km {
                return out(run_kcal(kg, km, 0.0), "km", Some(km), p.min);
            }
            if let Some(km) = base.run_km {
                return out(run_kcal(kg, km, 0.0), "typical", Some(km), None);
            }
        }
    }
    let hist = kcal_per_min(acts, p.kind, bmr_per_day, keep);
    let per_min = hist.map(|h| h.0).or_else(|| kg.map(|kg| default_per_min(p.kind, kg))).unwrap_or(0.0);
    match p.min.or_else(|| text_min(&p.text)) {
        Some(m) => out(per_min * m, "minutes", p.km, Some(m)),
        None => {
            let m = hist.map_or(45.0, |h| h.1);
            out(per_min * m, "typical_min", p.km, Some(m.round()))
        }
    }
}

/// Předpověď jednoho dne.
pub fn forecast_day(d: NaiveDate, plans: &[Planned], body: &Body, base: &Baseline, acts: &[Act], keep: f64) -> Forecast {
    let bmr = body.bmr(d, None).map(|b| b.kcal);
    let neat = if weekend(d) { base.neat_weekend } else { base.neat_weekday };
    let kg = body.kg(d);
    let plans: Vec<PlanKcal> = plans.iter().map(|p| plan_kcal(p, kg, base, acts, bmr.unwrap_or(1700.0), keep)).collect();
    let exercise: f64 = plans.iter().map(|p| p.kcal).sum();
    Forecast {
        date: d.to_string(),
        bmr: bmr.map(f64::round),
        neat,
        exercise,
        total: bmr.zip(neat).map(|(b, n)| ((b + n + exercise) * (1.0 + TEF)).round()),
        plans,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{day, GarminDay};
    use chrono::Duration;

    fn d(n: i64) -> NaiveDate {
        // 1. 3. 2027 je pondělí
        NaiveDate::from_ymd_opt(2027, 3, 1).unwrap() + Duration::days(n)
    }

    #[test]
    fn km_a_minuty_z_textu() {
        assert_eq!(text_km("Volný běh 12-18km"), Some(15.0));
        assert_eq!(text_km("Klus 10 km, pohodově"), Some(10.0));
        assert_eq!(text_km("Dlouhý 21,1 km"), Some(21.1));
        assert_eq!(text_km("2 km rozklus, 6x1km, 2 km výklus"), None);
        assert_eq!(text_km("Fartlek 8x1min"), None);
        assert_eq!(text_min("posilovna 45 min"), Some(45.0));
        assert_eq!(text_min("kolo 1,5 h"), Some(90.0));
        assert_eq!(text_min("kolo 90min"), Some(90.0));
        assert_eq!(text_min("kolo"), None);
        assert_eq!(text_min("Střídavý běh 50min: 10min volně - 10min tempo"), Some(50.0));
    }

    #[test]
    fn zaklad_vsedni_a_vikend() {
        let body = Body { lean: vec![(d(0), 60.0)], ..Default::default() };
        let mk = |n: i64, active: f64, worn: f64| day(d(n), GarminDay { total: Some(2500.0), active: Some(active), bmr: Some(1700.0), worn_s: Some(worn) }, &[], &body, 0.0);
        // po–pá 400, so–ne 800, jeden všední den bez hodinek se nepočítá
        let days: Vec<Day> = (0..7).map(|n| mk(n, if n >= 5 { 800.0 } else { 400.0 }, 86_400.0)).chain([mk(7, 50.0, 10_000.0)]).collect();
        let runs = vec![
            Act { date: d(0), sport: "running".into(), dist_m: 8000.0, dur_s: 2400.0, climb_m: 0.0, kcal: None },
            Act { date: d(2), sport: "trail_running".into(), dist_m: 12000.0, dur_s: 4000.0, climb_m: 0.0, kcal: None },
        ];
        let b = baseline(&days, &runs);
        assert_eq!((b.neat_weekday, b.neat_weekend, b.days, b.run_km, b.run_pace), (Some(400.0), Some(800.0), 7, Some(10.0), Some(317.0)));
        // bez víkendových dat se použije všední
        let b2 = baseline(&days[..5], &[]);
        assert_eq!(b2.neat_weekend, Some(400.0));
    }

    #[test]
    fn predpoved_dne() {
        let body = Body { lean: vec![(d(0), 60.0)], weight: vec![(d(0), 75.0)], ..Default::default() };
        let base = Baseline { neat_weekday: Some(400.0), neat_weekend: Some(800.0), days: 10, run_km: Some(9.0), run_pace: Some(360.0) };
        let bike = Act { date: d(0), sport: "road_biking".into(), dist_m: 30_000.0, dur_s: 3600.0, climb_m: 0.0, kcal: Some(700.0 + 1700.0 / 24.0) };
        let plans = vec![
            Planned { text: "Klus 10 km".into(), kind: "running", km: None, min: None },
            Planned { text: "Kolo 30 min".into(), kind: "cycling", km: None, min: None },
        ];
        let f = forecast_day(d(1), &plans, &body, &base, &[bike], 1.0);
        let bmr = crate::katch(60.0);
        assert_eq!(f.plans[0], PlanKcal { text: "Klus 10 km".into(), kind: "running", kcal: 750.0, basis: "km", km: Some(10.0), min: None });
        // kolo: 700 aktivních za 60 min (bazální Katch ~1666/den ≈ 69 za hodinu → aktivní ~702)
        assert_eq!(f.plans[1].basis, "minutes");
        assert!((f.plans[1].kcal - 351.0).abs() <= 2.0, "{:?}", f.plans[1]);
        assert_eq!(f.total, Some(((bmr + 400.0 + f.exercise) * 1.1).round()));
        // běh bez km: typický běh; neznámý sport bez historie: MET
        let g = forecast_day(d(5), &[Planned { text: "Běh".into(), kind: "running", km: None, min: None }, Planned { text: "Posilovna".into(), kind: "strength", km: None, min: None }], &body, &base, &[], 1.0);
        assert_eq!((g.plans[0].basis, g.plans[0].kcal, g.neat), ("typical", 675.0, Some(800.0)));
        assert_eq!((g.plans[1].basis, g.plans[1].min), ("typical_min", Some(45.0)));
        // běh na minuty: 50 min tempem 6:00 = 8,3 km, i když převedené úseky dají méně
        let m = forecast_day(d(1), &[Planned { text: "Střídavý běh 50min".into(), kind: "running", km: Some(3.7), min: None }], &body, &base, &[], 1.0);
        assert_eq!((m.plans[0].km, m.plans[0].kcal), (Some(8.3), (8.3f64 * 75.0).round()));
        assert!((g.plans[1].kcal - (3.5 * 75.0 / 60.0 * 45.0)).abs() < 1.0);
    }
}
