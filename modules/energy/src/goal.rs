//! Cíl a doporučený příjem dne (#352).
//!
//! Cíl si volí uživatel (udržet, hubnout mírně nebo víc, nabírat svaly); bez něj se nic nedoporučuje.
//! - Energie: výdej dne (Peaka, u dneška odhad celého dne podle plánu) ± úprava podle cíle. V den s tréninkem
//!   aspoň 90 minut se deficit půlí, aby trénink nebyl bez energie.
//! - Sacharidy v g na kg váhy podle délky tréninku dne (Burke, Jeukendrup, pozice AND/DC/ACSM 2016):
//!   klid 3–5, do hodiny 5–7, 1–3 h 6–10 g/kg; bereme střed pásma.
//! - Bílkoviny 1,7 g/kg, při hubnutí a nabírání 2,0 g/kg (zachování a stavba svalů).
//! - Tuky zbytek energie, aspoň 20 % kcal; když se nevejdou, ubere se sacharidů.
//! - Bez váhy: jen poměr z kcal (20 % bílkoviny, 50 % sacharidy, 30 % tuky).
//! - Jídla: pevné rozdělení dne z nastavení (výchozí snídaně 25 %, oběd 35 %, večeře 30 %, svačiny 10 %).
use crate::{activities, data, forecast::PlanKcal, Data, ID};
use anyhow::Result;
use chrono::NaiveDate;
use peaka_core::runtime::Runtime;
use serde::Serialize;

pub const GOALS: &[&str] = &["maintain", "lose_mild", "lose", "gain"];
pub const MEALS: &[&str] = &["breakfast", "lunch", "dinner", "snack"];
pub const DEFAULT_SPLIT: [f64; 4] = [25.0, 35.0, 30.0, 10.0];
/// Od kolika minut tréninku se deficit půlí.
pub const HEAVY_MIN: f64 = 90.0;
/// Nejmenší podíl tuků na energii.
pub const FAT_MIN: f64 = 0.20;

/// Úprava energie proti výdeji podle cíle (podíl).
pub fn adjust(goal: &str, minutes: f64) -> f64 {
    let a = match goal {
        "lose_mild" => -0.10,
        "lose" => -0.20,
        "gain" => 0.10,
        _ => 0.0,
    };
    if a < 0.0 && minutes >= HEAVY_MIN {
        a / 2.0
    } else {
        a
    }
}

/// Zátěž dne a sacharidy v g/kg podle minut tréninku.
pub fn carbs_gkg(minutes: f64) -> (&'static str, f64) {
    match minutes {
        m if m < 20.0 => ("rest", 3.5),
        m if m < 45.0 => ("light", 4.5),
        m if m < 75.0 => ("moderate", 6.0),
        m if m < 120.0 => ("high", 7.0),
        m if m < 180.0 => ("very_high", 8.0),
        _ => ("extreme", 9.0),
    }
}

pub fn protein_gkg(goal: &str) -> f64 {
    if goal == "maintain" {
        1.7
    } else {
        2.0
    }
}

/// Rozdělení dne do jídel z nastavení („25,35,30,10“); neplatné = výchozí. Vrací podíly se součtem 100.
pub fn split(s: Option<&str>) -> [f64; 4] {
    let v: Vec<f64> = s.unwrap_or("").split([',', ';', ' ']).filter(|x| !x.is_empty()).filter_map(|x| x.trim().parse::<f64>().ok()).collect();
    if v.len() != 4 || v.iter().any(|x| !(0.0..=100.0).contains(x)) {
        return DEFAULT_SPLIT;
    }
    let sum: f64 = v.iter().sum();
    if sum <= 0.0 {
        return DEFAULT_SPLIT;
    }
    [v[0] / sum * 100.0, v[1] / sum * 100.0, v[2] / sum * 100.0, v[3] / sum * 100.0]
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MealTarget {
    pub meal: &'static str,
    pub pct: f64,
    pub kcal: f64,
    pub protein: f64,
    pub carbs: f64,
    pub fat: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Target {
    pub kcal: f64,
    pub protein: f64,
    pub carbs: f64,
    pub fat: f64,
    /// g na kg váhy (bez váhy null)
    pub protein_gkg: Option<f64>,
    pub carbs_gkg: Option<f64>,
    /// úprava proti výdeji v % (−20 … +10)
    pub adjust_pct: f64,
    pub meals: Vec<MealTarget>,
}

fn r0(v: f64) -> f64 {
    v.round()
}

fn r1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

/// Cíle dne z výdeje, cíle, minut tréninku a váhy.
pub fn target(burn: f64, goal: &str, minutes: f64, kg: Option<f64>, split: [f64; 4]) -> Target {
    let adj = adjust(goal, minutes);
    let kcal = burn * (1.0 + adj);
    let (protein, carbs, fat, pg, cg) = match kg.filter(|k| (30.0..=250.0).contains(k)) {
        Some(kg) => {
            let pg = protein_gkg(goal);
            let cg = carbs_gkg(minutes).1;
            let p = kg * pg;
            let mut c = kg * cg;
            let mut f = (kcal - 4.0 * p - 4.0 * c) / 9.0;
            let fmin = kcal * FAT_MIN / 9.0;
            if f < fmin {
                f = fmin;
                c = ((kcal - 4.0 * p - 9.0 * f) / 4.0).max(0.0);
            }
            (p, c, f, Some(pg), Some(r1(c / kg)))
        }
        None => (kcal * 0.20 / 4.0, kcal * 0.50 / 4.0, kcal * 0.30 / 9.0, None, None),
    };
    let meals = MEALS
        .iter()
        .zip(split)
        .map(|(m, pct)| {
            let k = pct / 100.0;
            MealTarget { meal: m, pct: r0(pct), kcal: r0(kcal * k), protein: r0(protein * k), carbs: r0(carbs * k), fat: r0(fat * k) }
        })
        .collect();
    Target { kcal: r0(kcal), protein: r0(protein), carbs: r0(carbs), fat: r0(fat), protein_gkg: pg, carbs_gkg: cg, adjust_pct: r0(adj * 100.0), meals }
}

/// Minuty plánovaného tréninku: zadané minuty, jinak km obvyklým tempem.
pub fn plan_min(p: &PlanKcal, pace_s_km: f64) -> f64 {
    p.min.or_else(|| p.km.map(|km| km * pace_s_km / 60.0)).unwrap_or(0.0)
}

#[derive(Debug, Serialize)]
pub struct DayGoal {
    pub date: String,
    /// zvolený cíl, bez něj `null` (web nabídne výběr)
    pub goal: Option<String>,
    /// rozdělení dne do jídel v %
    pub split: [f64; 4],
    /// výdej dne; `forecast` = odhad (dnešek, příští dny)
    pub burn: Option<f64>,
    pub forecast: bool,
    /// minuty tréninku dne (hotové + zbývající plán) a zátěž
    pub minutes: f64,
    pub load: &'static str,
    pub weight_kg: Option<f64>,
    pub target: Option<Target>,
}

fn burn_of(d: &Data, date: NaiveDate, today: NaiveDate) -> (Option<f64>, bool, Vec<PlanKcal>) {
    let key = date.to_string();
    if date > today {
        return d.forecast.iter().find(|f| f.date == key).map_or((None, true, vec![]), |f| (f.total, true, f.plans.clone()));
    }
    let past = d.days.iter().find(|x| x.date == key).and_then(|x| x.total.or(x.garmin_total));
    if date == today {
        let t = match (d.today.total, past) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        return (t, true, d.today.plans.clone());
    }
    (past, false, vec![])
}

pub fn goal_of(rt: &Runtime) -> Option<String> {
    rt.config(ID).get("goal").map(str::trim).filter(|g| GOALS.contains(g)).map(str::to_string)
}

/// Cíl dne `date` (dnes `today`).
pub fn build(rt: &Runtime, date: NaiveDate, today: NaiveDate) -> Result<DayGoal> {
    let goal = goal_of(rt);
    let cfg = rt.config(ID);
    let sp = split(cfg.get("meal_split"));
    let back = (today - date).num_days();
    let d = data(rt, today, (back + 1).clamp(1, 366))?;
    let (burn, forecast, plans) = if back > 365 { (None, false, vec![]) } else { burn_of(&d, date, today) };
    let pace = d.baseline.run_pace.unwrap_or(360.0);
    let done: f64 = if date <= today { activities(rt, date, date)?.iter().map(|a| a.dur_s / 60.0).sum() } else { 0.0 };
    let minutes = (done + plans.iter().map(|p| plan_min(p, pace)).sum::<f64>()).round();
    let kg = crate::body(rt)?.kg(date);
    let target = goal.as_deref().zip(burn).map(|(g, b)| target(b, g, minutes, kg, sp));
    Ok(DayGoal { date: date.to_string(), goal, split: sp.map(r0), burn, forecast, minutes, load: carbs_gkg(minutes).0, weight_kg: kg.map(r1), target })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rozdeleni_dne() {
        assert_eq!(split(None), DEFAULT_SPLIT);
        assert_eq!(split(Some("20, 40, 30, 10")), [20.0, 40.0, 30.0, 10.0]);
        assert_eq!(split(Some("1,1,1,1")), [25.0; 4]);
        assert_eq!(split(Some("50,50")), DEFAULT_SPLIT);
        assert_eq!(split(Some("a,b,c,d")), DEFAULT_SPLIT);
        assert_eq!(split(Some("0,0,0,0")), DEFAULT_SPLIT);
    }

    #[test]
    fn zatez_a_uprava() {
        assert_eq!(carbs_gkg(0.0), ("rest", 3.5));
        assert_eq!(carbs_gkg(60.0), ("moderate", 6.0));
        assert_eq!(carbs_gkg(150.0), ("very_high", 8.0));
        assert_eq!(adjust("lose", 30.0), -0.20);
        // těžký trénink: poloviční deficit, přebytek zůstává
        assert_eq!(adjust("lose", 100.0), -0.10);
        assert_eq!(adjust("gain", 100.0), 0.10);
        assert_eq!(adjust("maintain", 0.0), 0.0);
    }

    #[test]
    fn cile_dne() {
        // udržet, 70 kg, hodina běhu, výdej 3000: B 119, S 420, T zbytek
        let t = target(3000.0, "maintain", 60.0, Some(70.0), DEFAULT_SPLIT);
        assert_eq!((t.kcal, t.protein, t.carbs), (3000.0, 119.0, 420.0));
        assert_eq!(t.fat, ((3000.0 - 4.0 * 119.0 - 4.0 * 420.0) / 9.0f64).round());
        assert_eq!(t.meals[0], MealTarget { meal: "breakfast", pct: 25.0, kcal: 750.0, protein: 30.0, carbs: 105.0, fat: ((3000.0 - 4.0 * 119.0 - 4.0 * 420.0) / 9.0 * 0.25f64).round() });
        assert_eq!(t.meals.iter().map(|m| m.kcal).sum::<f64>(), 3000.0);
        // hubnout v klidový den: 2000 kcal, tuky by vyšly pod 20 % → aspoň 20 %, sacharidů méně
        let l = target(2500.0, "lose", 0.0, Some(80.0), DEFAULT_SPLIT);
        assert_eq!((l.kcal, l.protein, l.adjust_pct), (2000.0, 160.0, -20.0));
        assert_eq!(l.fat, (2000.0 * 0.2 / 9.0f64).round());
        assert!(l.carbs < 80.0 * 3.5, "{l:?}");
        assert_eq!(l.carbs, ((2000.0 - 640.0 - 400.0) / 4.0f64).round());
        // bez váhy: poměr z kcal
        let n = target(2000.0, "gain", 0.0, None, DEFAULT_SPLIT);
        assert_eq!((n.kcal, n.protein, n.carbs, n.fat, n.protein_gkg), (2200.0, 110.0, 275.0, 73.0, None));
    }
}
