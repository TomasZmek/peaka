//! Strava (#344): vlastní databáze potravin a jídel, porce, receptury a zápisy jídel.
//!
//! Hodnoty jsou na 100 g, stejně jako na evropském štítku (nařízení 1169/2011) a v Open Food Facts:
//! kcal, bílkoviny, sacharidy, z toho cukry, tuky, z toho nasycené, vláknina, sůl. Externí databáze
//! (Open Food Facts, USDA…) jsou moduly se schopností `FoodSource`; jádro je zná jen přes trait
//! `Module` (BLUEPRINT 7.4). Co se z nich použije, uloží se do vlastní databáze, která tak roste podle
//! toho, co se opravdu jí. Zápis jídla si nese název a hodnoty spočítané pro své gramy, aby úprava
//! potraviny nepřepsala historii.
use crate::{
    audit::audit,
    module::Capability,
    runtime::Runtime,
    schema::{record_id, DEFAULT_ATHLETE, FOODS, FOOD_LOG},
    watch_api::fold,
    web::{col_f64, col_str},
};
use anyhow::{anyhow, bail, Result};
use axum::{
    extract::{Path as UrlPath, Query, State},
    http::StatusCode,
    response::{IntoResponse, Json, Response},
    routing::{self, post, put},
    Router,
};
use chrono::{Local, NaiveDate, NaiveTime};
use polars::prelude::*;
use rand::{rngs::OsRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{collections::HashMap, sync::Arc, time::Duration};

/// Vlastní zápis (ručně nebo ze štítku).
pub const SOURCE_OWN: &str = "own";
pub const SOURCE_LABEL: &str = "label";
/// Jídla dne v pořadí, v jakém je ukazuje přehled.
pub const MEALS: &[(&str, &str)] =
    &[("breakfast", crate::tr!("Snídaně")), ("lunch", crate::tr!("Oběd")), ("dinner", crate::tr!("Večeře")), ("snack", crate::tr!("Svačiny"))];
/// Jak dlouho se čeká na externí databázi.
const PROVIDER_TIMEOUT: Duration = Duration::from_secs(8);

/// Nutriční hodnoty (na 100 g u potraviny, na zapsané gramy u zápisu). Chybějící = neznámé.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct Nutrients {
    pub kcal: Option<f64>,
    pub protein: Option<f64>,
    pub carbs: Option<f64>,
    pub sugar: Option<f64>,
    pub fat: Option<f64>,
    pub sat_fat: Option<f64>,
    pub fiber: Option<f64>,
    pub salt: Option<f64>,
}

/// Názvy sloupců v pořadí polí `Nutrients`.
pub const NUTRIENTS: [&str; 8] = ["kcal", "protein", "carbs", "sugar", "fat", "sat_fat", "fiber", "salt"];

impl Nutrients {
    pub fn get(&self) -> [Option<f64>; 8] {
        [self.kcal, self.protein, self.carbs, self.sugar, self.fat, self.sat_fat, self.fiber, self.salt]
    }

    pub fn from_array(v: [Option<f64>; 8]) -> Self {
        Nutrients { kcal: v[0], protein: v[1], carbs: v[2], sugar: v[3], fat: v[4], sat_fat: v[5], fiber: v[6], salt: v[7] }
    }

    /// Hodnoty pro dané gramy (z hodnot na 100 g), zaokrouhlené na desetiny.
    pub fn for_grams(&self, g: f64) -> Self {
        Self::from_array(self.get().map(|v| v.map(|x| round1(x * g / 100.0))))
    }

    /// Součet; neznámá hodnota se počítá jako 0, výsledek je neznámý, jen když chybí všude.
    pub fn add(&self, o: &Nutrients) -> Self {
        let (a, b) = (self.get(), o.get());
        Self::from_array(std::array::from_fn(|i| match (a[i], b[i]) {
            (None, None) => None,
            (x, y) => Some(round1(x.unwrap_or(0.0) + y.unwrap_or(0.0))),
        }))
    }
}

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Portion {
    pub name: String,
    pub g: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Ingredient {
    pub food_id: String,
    pub g: f64,
    /// název k zobrazení (doplní se při čtení)
    #[serde(default, skip_deserializing)]
    pub name: String,
}

/// Varianta jídla (#349): jiné složení téže porce, např. 6 knedlíků místo 4, nebo s rýží místo brambor.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Variant {
    pub name: String,
    pub ingredients: Vec<Ingredient>,
    /// hmotnost porce (součet surovin), jen při čtení
    #[serde(default, skip_deserializing)]
    pub g: f64,
    /// hodnoty na 100 g, jen při čtení
    #[serde(default, skip_deserializing)]
    pub per100: Nutrients,
    /// odhad glykemické nálože na 100 g, jen při čtení
    #[serde(default, skip_deserializing)]
    pub gl: Option<f64>,
}

/// Potravina nebo uložené jídlo / receptura.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Food {
    /// prázdné = zatím neuložená (výsledek z externí databáze)
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub external_id: String,
    /// `food` | `recipe`
    #[serde(default)]
    pub kind: String,
    pub name: String,
    #[serde(default)]
    pub brand: String,
    #[serde(default)]
    pub barcode: String,
    #[serde(flatten)]
    pub per100: Nutrients,
    /// hmotnost balení; u receptury hmotnost hotového jídla
    #[serde(default)]
    pub package_g: Option<f64>,
    #[serde(default)]
    pub portions: Vec<Portion>,
    #[serde(default)]
    pub ingredients: Vec<Ingredient>,
    /// varianty jídla (jen u receptury); první je výchozí složení
    #[serde(default)]
    pub variants: Vec<Variant>,
    /// vlastní glykemický index (přednost před tabulkou)
    #[serde(default)]
    pub gi: Option<f64>,
    /// GI použitý pro odhad: vlastní, z tabulky podle názvu, u receptury vážený; jen při čtení
    #[serde(default, skip_deserializing)]
    pub gi_est: Option<f64>,
    /// odhad glykemické nálože na 100 g, jen při čtení
    #[serde(default, skip_deserializing)]
    pub gl: Option<f64>,
    #[serde(default)]
    pub updated: String,
    /// kolikrát se zapsala (řazení výsledků), jen při čtení
    #[serde(default, skip_deserializing)]
    pub uses: usize,
    /// kdy se zapsala naposledy (den zápisu), jen při čtení
    #[serde(default, skip_deserializing)]
    pub last: String,
}

fn new_hex() -> String {
    let mut b = [0u8; 6];
    OsRng.fill_bytes(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn opt(s: &str) -> Option<String> {
    (!s.trim().is_empty()).then(|| s.trim().to_string())
}

// ---------- kontrola a výpočty ----------

/// Čárový kód: 8, 12, 13 nebo 14 číslic (EAN-8, UPC-A, EAN-13, GTIN-14); prázdný = žádný.
pub fn clean_barcode(s: &str) -> Result<String> {
    let d: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    if d.is_empty() {
        return Ok(d);
    }
    if !d.chars().all(|c| c.is_ascii_digit()) || ![8, 12, 13, 14].contains(&d.len()) {
        bail!(crate::tr!("čárový kód má mít 8, 12, 13 nebo 14 číslic"));
    }
    Ok(d)
}

/// Kontrola potraviny před uložením: název, rozsahy hodnot na 100 g, porce.
pub fn validate(mut f: Food) -> Result<Food> {
    if f.gi.is_some_and(|g| !(1.0..=110.0).contains(&g)) {
        bail!(crate::tr!("glykemický index mimo rozsah 1–110"));
    }
    f.name = f.name.trim().to_string();
    f.brand = f.brand.trim().to_string();
    if f.name.is_empty() || f.name.chars().count() > 200 {
        bail!(crate::tr!("název potraviny: 1–200 znaků"));
    }
    f.barcode = clean_barcode(&f.barcode)?;
    if f.kind != "recipe" {
        f.kind = "food".into();
    }
    let v = f.per100.get();
    for (i, x) in v.iter().enumerate() {
        let max = if i == 0 { 950.0 } else { 100.0 };
        if x.is_some_and(|x| !(0.0..=max).contains(&x) || !x.is_finite()) {
            bail!(crate::trf!("hodnota {co} na 100 g mimo rozsah 0–{max}", co = NUTRIENTS[i], max = max));
        }
    }
    if f.kind == "food" && f.per100.kcal.is_none() {
        bail!(crate::tr!("potravina potřebuje aspoň kcal na 100 g"));
    }
    if f.package_g.is_some_and(|g| !(0.0..=100_000.0).contains(&g)) {
        bail!(crate::tr!("hmotnost balení mimo rozsah"));
    }
    f.portions.retain(|p| !p.name.trim().is_empty());
    for p in &mut f.portions {
        p.name = p.name.trim().to_string();
        if !(0.1..=10_000.0).contains(&p.g) {
            bail!(crate::trf!("porce „{porce}“: gramy mimo rozsah", porce = p.name));
        }
    }
    Ok(f)
}

/// Rozpory v hodnotách na 100 g k ruční kontrole (štítek #347, ruční zápis): energie proti makroživinám
/// (4 kcal/g bílkoviny a sacharidy, 9 tuky, 2 vláknina), cukry nad sacharidy, nasycené nad tuky.
pub fn check(n: &Nutrients) -> Vec<&'static str> {
    let mut out = vec![];
    if let (Some(k), Some(p), Some(c), Some(f)) = (n.kcal, n.protein, n.carbs, n.fat) {
        let est = 4.0 * p + 4.0 * c + 9.0 * f + 2.0 * n.fiber.unwrap_or(0.0);
        if (k - est).abs() > (0.15 * k.max(est)).max(15.0) {
            out.push(crate::tr!("energie nesedí na makroživiny"));
        }
    }
    if n.sugar.zip(n.carbs).is_some_and(|(s, c)| s > c + 0.1) {
        out.push(crate::tr!("cukry jsou vyšší než sacharidy"));
    }
    if n.sat_fat.zip(n.fat).is_some_and(|(s, f)| s > f + 0.1) {
        out.push(crate::tr!("nasycené tuky jsou vyšší než tuky"));
    }
    if [n.protein, n.carbs, n.fat, n.fiber, n.salt].iter().map(|x| x.unwrap_or(0.0)).sum::<f64>() > 100.5 {
        out.push(crate::tr!("součet složek je přes 100 g"));
    }
    out
}

/// Rozpor k ruční kontrole i s poli, kterých se týká (zvýrazní je web).
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Warning {
    pub message: &'static str,
    pub fields: Vec<&'static str>,
}

/// Kontroly hodnot ze štítku (#347): jako [`check`], navíc kJ proti kcal (1 kcal = 4,184 kJ).
pub fn label_warnings(n: &Nutrients, energy_kj: Option<f64>) -> Vec<Warning> {
    let fields = |m: &str| -> Vec<&'static str> {
        match m {
            "energie nesedí na makroživiny" => vec!["kcal", "protein", "carbs", "fat"],
            "cukry jsou vyšší než sacharidy" => vec!["sugar", "carbs"],
            "nasycené tuky jsou vyšší než tuky" => vec!["sat_fat", "fat"],
            _ => vec!["protein", "carbs", "fat", "fiber", "salt"],
        }
    };
    let mut out: Vec<Warning> = check(n).into_iter().map(|m| Warning { message: m, fields: fields(m) }).collect();
    if let (Some(kj), Some(kcal)) = (energy_kj, n.kcal) {
        if kcal > 0.0 && ((kj / kcal) - 4.184).abs() > 0.15 {
            out.push(Warning { message: crate::tr!("kJ a kcal na štítku si neodpovídají"), fields: vec!["kcal"] });
        }
    }
    for (k, v) in NUTRIENTS.iter().zip(n.get()) {
        if v.is_none() && ["kcal", "protein", "carbs", "fat"].contains(k) {
            out.push(Warning { message: crate::tr!("některá hodnota se ze štítku nepřečetla"), fields: vec![k] });
        }
    }
    out.dedup_by(|a, b| a.message == b.message && {
        b.fields.extend(a.fields.iter().copied());
        true
    });
    out
}

/// Výsledek čtení štítku z modulu: návrh potraviny (neuložený) a energie v kJ, pokud na štítku byla.
#[derive(Serialize, Debug, Clone, Default)]
pub struct LabelRead {
    pub food: Food,
    pub energy_kj: Option<f64>,
}

/// Hodnoty receptury na 100 g ze složení; hmotnost hotového jídla (`cooked_g`) zohlední odpar vody.
pub fn recipe_per100(ingredients: &[(f64, Nutrients)], cooked_g: Option<f64>) -> Result<Nutrients> {
    let raw: f64 = ingredients.iter().map(|(g, _)| g).sum();
    if raw <= 0.0 {
        bail!(crate::tr!("receptura potřebuje aspoň jednu surovinu s gramy"));
    }
    let total = ingredients.iter().fold(Nutrients::default(), |acc, (g, n)| acc.add(&n.for_grams(*g)));
    let weight = cooked_g.filter(|g| *g > 0.0).unwrap_or(raw);
    Ok(Nutrients::from_array(total.get().map(|v| v.map(|x| round1(x / weight * 100.0)))))
}

// ---------- čtení a zápis ----------

fn portions_of(s: &str) -> Vec<Portion> {
    serde_json::from_str(s).unwrap_or_default()
}

fn ingredients_of(s: &str) -> Vec<Ingredient> {
    serde_json::from_str(s).unwrap_or_default()
}

fn variants_of(s: &str) -> Vec<Variant> {
    serde_json::from_str(s).unwrap_or_default()
}

/// Všechny potraviny z vlastní databáze i s počtem zápisů.
pub fn load(rt: &Runtime) -> Result<Vec<Food>> {
    let Some(df) = rt.store.read(&FOODS)? else { return Ok(vec![]) };
    let s = |c: &str| col_str(&df, c);
    let (id, source, ext, kind, name, brand, code, port, ingr, upd) =
        (s("id"), s("source"), s("external_id"), s("kind"), s("name"), s("brand"), s("barcode"), s("portions_json"), s("ingredients_json"), s("updated"));
    let nut: Vec<Vec<Option<f64>>> = NUTRIENTS.iter().map(|c| col_f64(&df, c)).collect();
    let pkg = col_f64(&df, "package_g");
    let (gi, variants) = (col_f64(&df, "gi"), s("variants_json"));
    let uses = uses(rt)?;
    let mut out: Vec<Food> = (0..df.height())
        .map(|i| Food {
            id: id[i].clone(),
            source: source[i].clone(),
            external_id: ext[i].clone(),
            kind: kind[i].clone(),
            name: name[i].clone(),
            brand: brand[i].clone(),
            barcode: code[i].clone(),
            per100: Nutrients::from_array(std::array::from_fn(|k| nut[k][i])),
            package_g: pkg[i],
            portions: portions_of(&port[i]),
            ingredients: ingredients_of(&ingr[i]),
            variants: variants.get(i).map(|v| variants_of(v)).unwrap_or_default(),
            gi: gi.get(i).copied().flatten(),
            gi_est: None,
            gl: None,
            updated: upd[i].clone(),
            uses: uses.get(&id[i]).map_or(0, |u| u.0),
            last: uses.get(&id[i]).map(|u| u.1.clone()).unwrap_or_default(),
        })
        .collect();
    let names: HashMap<String, String> = out.iter().map(|f| (f.id.clone(), f.name.clone())).collect();
    for f in &mut out {
        for i in f.ingredients.iter_mut().chain(f.variants.iter_mut().flat_map(|v| v.ingredients.iter_mut())) {
            i.name = names.get(&i.food_id).cloned().unwrap_or_default();
        }
    }
    estimate(&mut out);
    Ok(out)
}

/// Odhady při čtení (#349): GI a glykemická nálož potravin podle tabulky, receptur ze surovin, hodnoty variant.
fn estimate(foods: &mut [Food]) {
    for f in foods.iter_mut().filter(|f| f.kind != "recipe") {
        f.gi_est = f.gi.or_else(|| crate::gi::lookup(&f.name).map(|c| c.gi));
        f.gl = crate::gi::gl_food(f.per100.carbs, f.gi_est);
    }
    // receptura může obsahovat jinou recepturu: pár průchodů stačí
    for _ in 0..3 {
        let snap: HashMap<String, (Nutrients, Option<f64>)> = foods.iter().map(|f| (f.id.clone(), (f.per100, f.gl))).collect();
        let parts = |ings: &[Ingredient]| -> Vec<(f64, Option<f64>, Option<f64>)> {
            ings.iter().map(|i| snap.get(&i.food_id).map_or((i.g, None, None), |(n, gl)| (i.g, n.carbs, *gl))).collect()
        };
        for f in foods.iter_mut().filter(|f| f.kind == "recipe") {
            if let Some(gi) = f.gi {
                (f.gi_est, f.gl) = (Some(gi), crate::gi::gl_food(f.per100.carbs, Some(gi)));
            } else {
                let p = parts(&f.ingredients);
                let (gl, gi) = crate::gi::gl_mix(&p);
                let weight = f.package_g.filter(|g| *g > 0.0).unwrap_or_else(|| p.iter().map(|x| x.0).sum());
                f.gl = gl.filter(|_| weight > 0.0).map(|x| crate::gi::round1(x / weight * 100.0));
                f.gi_est = gi;
            }
            for v in &mut f.variants {
                let p = parts(&v.ingredients);
                v.g = round1(p.iter().map(|x| x.0).sum());
                let n: Vec<(f64, Nutrients)> = v.ingredients.iter().map(|i| (i.g, snap.get(&i.food_id).map(|x| x.0).unwrap_or_default())).collect();
                v.per100 = recipe_per100(&n, None).unwrap_or_default();
                v.gl = match f.gi {
                    Some(gi) => crate::gi::gl_food(v.per100.carbs, Some(gi)),
                    None => crate::gi::gl_mix(&p).0.filter(|_| v.g > 0.0).map(|x| crate::gi::round1(x / v.g * 100.0)),
                };
            }
        }
    }
}

/// Potravina → (počet zápisů, poslední den a čas zápisu).
fn uses(rt: &Runtime) -> Result<HashMap<String, (usize, String)>> {
    let mut out: HashMap<String, (usize, String)> = HashMap::new();
    if let Some(df) = rt.store.read(&FOOD_LOG)? {
        for (id, when) in col_str(&df, "food_id").into_iter().zip(col_str(&df, "created")) {
            let e = out.entry(id).or_default();
            e.0 += 1;
            if when > e.1 {
                e.1 = when;
            }
        }
    }
    Ok(out)
}

pub fn get(rt: &Runtime, id: &str) -> Result<Option<Food>> {
    Ok(load(rt)?.into_iter().find(|f| f.id == id))
}

fn food_row(f: &Food) -> Result<DataFrame> {
    let mut cols: Vec<Column> = vec![
        Column::new("id".into(), [f.id.as_str()]),
        Column::new("athlete_id".into(), [DEFAULT_ATHLETE]),
        Column::new("source".into(), [f.source.as_str()]),
        Column::new("external_id".into(), [f.external_id.as_str()]),
        Column::new("kind".into(), [f.kind.as_str()]),
        Column::new("name".into(), [f.name.as_str()]),
        Column::new("brand".into(), [f.brand.as_str()]),
        Column::new("barcode".into(), [f.barcode.as_str()]),
        Column::new("package_g".into(), [f.package_g]),
        Column::new("portions_json".into(), [serde_json::to_string(&f.portions)?]),
        Column::new("ingredients_json".into(), [serde_json::to_string(&f.ingredients.iter().map(|i| json!({"food_id": i.food_id, "g": i.g})).collect::<Vec<_>>())?]),
        Column::new("updated".into(), [f.updated.as_str()]),
        Column::new("gi".into(), [f.gi]),
        Column::new(
            "variants_json".into(),
            [serde_json::to_string(&f.variants.iter().map(|v| json!({"name": v.name, "ingredients": v.ingredients.iter().map(|i| json!({"food_id": i.food_id, "g": i.g})).collect::<Vec<_>>()})).collect::<Vec<_>>())?],
        ),
    ];
    for (c, v) in NUTRIENTS.iter().zip(f.per100.get()) {
        cols.push(Column::new((*c).into(), [v]));
    }
    Ok(DataFrame::new(cols)?)
}

/// Uloží potravinu do vlastní databáze. Bez id se nejdřív hledá stejná (stejný zdroj a id v něm, nebo stejný
/// čárový kód), aby se převzatá potravina nezdvojila; jinak dostane nové id. Receptura si hodnoty spočítá.
pub fn save(rt: &Runtime, f: Food) -> Result<Food> {
    let mut f = validate(f)?;
    let all = load(rt)?;
    if f.kind == "recipe" {
        let by_id: HashMap<&str, &Food> = all.iter().map(|x| (x.id.as_str(), x)).collect();
        let mut parts = vec![];
        for i in &f.ingredients {
            let food = by_id.get(i.food_id.as_str()).ok_or_else(|| anyhow!(crate::trf!("surovina {id} není v databázi", id = i.food_id)))?;
            if food.id == f.id {
                bail!(crate::tr!("receptura nemůže obsahovat sama sebe"));
            }
            if !(0.1..=10_000.0).contains(&i.g) {
                bail!(crate::tr!("gramy suroviny mimo rozsah"));
            }
            parts.push((i.g, food.per100));
        }
        f.per100 = recipe_per100(&parts, f.package_g)?;
        check_variants(&f, &by_id)?;
    } else {
        f.variants.clear();
    }
    if f.source.is_empty() {
        f.source = SOURCE_OWN.into();
    }
    if f.id.is_empty() {
        let same = all.iter().find(|x| {
            (!f.external_id.is_empty() && x.source == f.source && x.external_id == f.external_id) || (!f.barcode.is_empty() && x.barcode == f.barcode)
        });
        f.id = match same {
            Some(x) => x.id.clone(),
            None if !f.external_id.is_empty() => record_id(&f.source, &f.external_id),
            None => record_id(SOURCE_OWN, &new_hex()),
        };
    } else if !all.iter().any(|x| x.id == f.id) {
        bail!(crate::tr!("potravina neexistuje"));
    }
    f.updated = Local::now().format("%Y-%m-%dT%H:%M:%S").to_string();
    rt.store.upsert(&FOODS, food_row(&f)?)?;
    audit("food-save", &f.id);
    Ok(get(rt, &f.id)?.unwrap_or(f))
}

/// Varianty receptury: nejvýš 8, neprázdné a různé názvy, suroviny z databáze v rozumných gramech.
fn check_variants(f: &Food, by_id: &HashMap<&str, &Food>) -> Result<()> {
    if f.variants.len() > 8 {
        bail!(crate::tr!("jídlo může mít nejvýš 8 variant"));
    }
    let mut names = std::collections::HashSet::new();
    for v in &f.variants {
        let name = v.name.trim();
        if name.is_empty() || name.chars().count() > 60 || !names.insert(name.to_lowercase()) {
            bail!(crate::tr!("každá varianta potřebuje vlastní název do 60 znaků"));
        }
        if v.ingredients.is_empty() {
            bail!(crate::trf!("varianta „{v}“ nemá žádnou surovinu", v = name));
        }
        for i in &v.ingredients {
            if !by_id.contains_key(i.food_id.as_str()) || i.food_id == f.id {
                bail!(crate::trf!("surovina {id} není v databázi", id = i.food_id));
            }
            if !(0.1..=10_000.0).contains(&i.g) {
                bail!(crate::tr!("gramy suroviny mimo rozsah"));
            }
        }
    }
    Ok(())
}

/// Výsledek hromadného uložení.
#[derive(Debug, Default, PartialEq, Serialize)]
pub struct Bulk {
    pub added: usize,
    pub updated: usize,
}

/// Hromadné uložení převzatých potravin (import databáze, #369): jedno čtení a jeden zápis tabulky. Každá
/// potravina musí mít zdroj a id v něm; stejná (zdroj + id) se aktualizuje, nic se nezdvojí. Jen potraviny,
/// ne receptury; neplatné se odmítnou celé (kontrolu dělá volající předem přes `validate`).
pub fn save_many(rt: &Runtime, foods: Vec<Food>) -> Result<Bulk> {
    let all = load(rt)?;
    let known: HashMap<(&str, &str), &str> = all.iter().filter(|x| !x.external_id.is_empty()).map(|x| ((x.source.as_str(), x.external_id.as_str()), x.id.as_str())).collect();
    let now = Local::now().format("%Y-%m-%dT%H:%M:%S").to_string();
    let (mut out, mut bulk, mut seen) = (None::<DataFrame>, Bulk::default(), std::collections::HashSet::new());
    for f in foods {
        let mut f = validate(f)?;
        if f.source.is_empty() || f.source == SOURCE_OWN || f.external_id.is_empty() || f.kind != "food" {
            bail!(crate::tr!("hromadně jde uložit jen převzatá potravina se zdrojem a jejím id"));
        }
        if !seen.insert((f.source.clone(), f.external_id.clone())) {
            continue;
        }
        match known.get(&(f.source.as_str(), f.external_id.as_str())) {
            Some(id) => {
                f.id = id.to_string();
                bulk.updated += 1;
            }
            None => {
                f.id = record_id(&f.source, &f.external_id);
                bulk.added += 1;
            }
        }
        f.updated = now.clone();
        let row = food_row(&f)?;
        match out.as_mut() {
            Some(df) => {
                df.vstack_mut(&row)?;
            }
            None => out = Some(row),
        }
    }
    if let Some(df) = out {
        rt.store.upsert(&FOODS, df)?;
        audit("food-import", &format!("{} nových, {} aktualizováno", bulk.added, bulk.updated));
    }
    Ok(bulk)
}

pub fn delete(rt: &Runtime, id: &str) -> Result<bool> {
    Ok(rt.store.delete_ids(&FOODS, &[id.to_string()])? > 0)
}

/// Hledání ve vlastní databázi: všechna slova dotazu v názvu nebo značce (bez diakritiky), čárový kód přesně.
/// Nejdřív nejčastěji zapisované.
pub fn search(foods: &[Food], q: &str, limit: usize) -> Vec<Food> {
    let words: Vec<String> = fold(q).split_whitespace().map(str::to_string).collect();
    let code = q.trim();
    let mut hits: Vec<&Food> = foods
        .iter()
        .filter(|f| {
            if !code.is_empty() && code.chars().all(|c| c.is_ascii_digit()) && f.barcode == code {
                return true;
            }
            let hay = fold(&format!("{} {}", f.name, f.brand));
            !words.is_empty() && words.iter().all(|w| hay.contains(w.as_str()))
        })
        .collect();
    if words.is_empty() && code.is_empty() {
        // prázdný dotaz: naposledy zapsané (rychlé přidání)
        let mut recent: Vec<&Food> = foods.iter().filter(|f| f.uses > 0).collect();
        recent.sort_by(|a, b| b.last.cmp(&a.last));
        return recent.into_iter().take(limit).cloned().collect();
    }
    hits.sort_by(|a, b| b.uses.cmp(&a.uses).then_with(|| a.name.len().cmp(&b.name.len())).then_with(|| a.name.cmp(&b.name)));
    hits.into_iter().take(limit).cloned().collect()
}

// ---------- zápisy jídel ----------

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: String,
    pub date: String,
    pub time: String,
    pub meal: String,
    pub food_id: String,
    pub name: String,
    pub grams: f64,
    pub portion: String,
    #[serde(flatten)]
    pub n: Nutrients,
    /// odhad glykemické nálože zapsaného množství
    pub gl: Option<f64>,
    pub note: String,
}

/// Nový nebo upravený zápis. Gramy přímo, nebo porce (`portion` = název uložené porce) × počet.
#[derive(Deserialize, Debug, Default)]
pub struct EntryIn {
    pub date: String,
    #[serde(default)]
    pub time: String,
    pub meal: String,
    pub food_id: String,
    #[serde(default)]
    pub grams: Option<f64>,
    #[serde(default)]
    pub portion: String,
    #[serde(default)]
    pub count: Option<f64>,
    /// varianta jídla (#349); bez gramů a porce se zapíše celá porce varianty × počet
    #[serde(default)]
    pub variant: String,
    #[serde(default)]
    pub note: String,
}

pub fn parse_date(s: &str) -> Result<NaiveDate> {
    NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").map_err(|_| anyhow!(crate::tr!("datum ve tvaru RRRR-MM-DD")))
}

/// Zápis z formuláře: kontrola, gramy z porce, hodnoty pro gramy.
pub fn entry(e: &EntryIn, food: &Food, id: Option<String>) -> Result<Entry> {
    let date = parse_date(&e.date)?;
    let time = e.time.trim();
    if !time.is_empty() && (time.len() != 5 || NaiveTime::parse_from_str(time, "%H:%M").is_err()) {
        bail!(crate::tr!("čas ve tvaru HH:MM"));
    }
    if !MEALS.iter().any(|(k, _)| *k == e.meal) {
        bail!(crate::tr!("neznámé jídlo dne"));
    }
    let count = e.count.unwrap_or(1.0);
    let variant = match opt(&e.variant) {
        Some(v) => Some(food.variants.iter().find(|x| x.name == v).ok_or_else(|| anyhow!(crate::trf!("varianta „{v}“ u jídla není", v = v)))?),
        None => None,
    };
    let (per100, gl100) = variant.map_or((food.per100, food.gl), |v| (v.per100, v.gl));
    let (grams, portion) = match (e.grams, opt(&e.portion), variant) {
        (None, None, Some(v)) => (v.g * count, if count == 1.0 { v.name.clone() } else { format!("{} × {}", fmt_count(count), v.name) }),
        (_, Some(p), _) => {
            let pg = food.portions.iter().find(|x| x.name == p).ok_or_else(|| anyhow!(crate::trf!("porce „{porce}“ u potraviny není", porce = p)))?;
            (pg.g * count, if count == 1.0 { p } else { format!("{} × {p}", fmt_count(count)) })
        }
        (Some(g), None, _) => (g, String::new()),
        (None, None, None) => bail!(crate::tr!("zadej gramy nebo porci")),
    };
    if !(0.1..=10_000.0).contains(&grams) || !(0.05..=100.0).contains(&count) {
        bail!(crate::tr!("gramy mimo rozsah"));
    }
    Ok(Entry {
        id: id.unwrap_or_else(|| record_id(SOURCE_OWN, &new_hex())),
        date: date.to_string(),
        time: time.to_string(),
        meal: e.meal.clone(),
        food_id: food.id.clone(),
        name: match (variant, food.brand.is_empty()) {
            (Some(v), _) => format!("{} ({})", food.name, v.name),
            (None, true) => food.name.clone(),
            (None, false) => format!("{} ({})", food.name, food.brand),
        },
        grams: round1(grams),
        portion,
        n: per100.for_grams(grams),
        gl: gl100.map(|x| round1(x * grams / 100.0)),
        note: e.note.trim().chars().take(500).collect(),
    })
}

fn fmt_count(c: f64) -> String {
    if c.fract() == 0.0 { format!("{c:.0}") } else { format!("{c}").replace('.', ",") }
}

fn entry_row(e: &Entry) -> Result<DataFrame> {
    let mut cols: Vec<Column> = vec![
        Column::new("id".into(), [e.id.as_str()]),
        Column::new("athlete_id".into(), [DEFAULT_ATHLETE]),
        Column::new("date".into(), [e.date.as_str()]),
        Column::new("time".into(), [e.time.as_str()]),
        Column::new("meal".into(), [e.meal.as_str()]),
        Column::new("food_id".into(), [e.food_id.as_str()]),
        Column::new("name".into(), [e.name.as_str()]),
        Column::new("grams".into(), [e.grams]),
        Column::new("portion".into(), [e.portion.as_str()]),
        Column::new("note".into(), [e.note.as_str()]),
        Column::new("created".into(), [Local::now().format("%Y-%m-%dT%H:%M:%S").to_string()]),
        Column::new("gl".into(), [e.gl]),
    ];
    for (c, v) in NUTRIENTS.iter().zip(e.n.get()) {
        cols.push(Column::new((*c).into(), [v]));
    }
    Ok(DataFrame::new(cols)?)
}

pub fn save_entry(rt: &Runtime, e: &Entry) -> Result<()> {
    rt.store.upsert(&FOOD_LOG, entry_row(e)?)?;
    Ok(())
}

/// Zápisy za období (včetně), seřazené podle data, jídla a času.
pub fn entries(rt: &Runtime, from: &str, to: &str) -> Result<Vec<Entry>> {
    let Some(df) = rt.store.read(&FOOD_LOG)? else { return Ok(vec![]) };
    let s = |c: &str| col_str(&df, c);
    let (id, date, time, meal, food, name, portion, note) = (s("id"), s("date"), s("time"), s("meal"), s("food_id"), s("name"), s("portion"), s("note"));
    let grams = col_f64(&df, "grams");
    let nut: Vec<Vec<Option<f64>>> = NUTRIENTS.iter().map(|c| col_f64(&df, c)).collect();
    let created = s("created");
    let gl = col_f64(&df, "gl");
    let order = |m: &str| MEALS.iter().position(|(k, _)| *k == m).unwrap_or(9);
    let mut idx: Vec<usize> = (0..df.height()).filter(|&i| date[i].as_str() >= from && date[i].as_str() <= to).collect();
    idx.sort_by(|&a, &b| (&date[a], order(&meal[a]), &time[a], &created[a]).cmp(&(&date[b], order(&meal[b]), &time[b], &created[b])));
    Ok(idx
        .into_iter()
        .map(|i| Entry {
            id: id[i].clone(),
            date: date[i].clone(),
            time: time[i].clone(),
            meal: meal[i].clone(),
            food_id: food[i].clone(),
            name: name[i].clone(),
            grams: grams[i].unwrap_or(0.0),
            portion: portion[i].clone(),
            n: Nutrients::from_array(std::array::from_fn(|k| nut[k][i])),
            gl: gl.get(i).copied().flatten(),
            note: note[i].clone(),
        })
        .collect())
}

#[derive(Serialize, Debug)]
pub struct MealSum {
    pub meal: &'static str,
    pub label: &'static str,
    pub entries: Vec<Entry>,
    #[serde(flatten)]
    pub n: Nutrients,
    /// součet známých odhadů glykemické nálože
    pub gl: Option<f64>,
}

#[derive(Serialize, Debug)]
pub struct DayView {
    pub date: String,
    pub meals: Vec<MealSum>,
    pub total: Nutrients,
    /// součet známých odhadů glykemické nálože dne
    pub gl: Option<f64>,
}

fn gl_sum(it: impl Iterator<Item = Option<f64>>) -> Option<f64> {
    it.flatten().fold(None, |acc: Option<f64>, x| Some(round1(acc.unwrap_or(0.0) + x)))
}

pub fn day(rt: &Runtime, date: NaiveDate) -> Result<DayView> {
    let d = date.to_string();
    let all = entries(rt, &d, &d)?;
    let meals: Vec<MealSum> = MEALS
        .iter()
        .map(|(k, label)| {
            let entries: Vec<Entry> = all.iter().filter(|e| e.meal == *k).cloned().collect();
            let n = entries.iter().fold(Nutrients::default(), |acc, e| acc.add(&e.n));
            let gl = gl_sum(entries.iter().map(|e| e.gl));
            MealSum { meal: k, label, entries, n, gl }
        })
        .collect();
    let total = meals.iter().fold(Nutrients::default(), |acc, m| acc.add(&m.n));
    let gl = gl_sum(meals.iter().map(|m| m.gl));
    Ok(DayView { date: d, meals, total, gl })
}

/// Zkopíruje zápisy z jiného dne (celý den nebo jedno jídlo) do dne `to`; hodnoty zůstanou, jak byly zapsané.
pub fn copy_day(rt: &Runtime, from: NaiveDate, to: NaiveDate, meal: Option<&str>) -> Result<Vec<Entry>> {
    if from == to {
        bail!(crate::tr!("vyber jiný den"));
    }
    let src = entries(rt, &from.to_string(), &from.to_string())?;
    let out: Vec<Entry> = src
        .into_iter()
        .filter(|e| meal.is_none_or(|m| e.meal == m))
        .map(|e| Entry { id: record_id(SOURCE_OWN, &new_hex()), date: to.to_string(), ..e })
        .collect();
    for e in &out {
        save_entry(rt, e)?;
    }
    Ok(out)
}

// ---------- externí databáze (moduly) ----------

/// Výsledky jednoho modulu databáze potravin.
#[derive(Serialize, Debug)]
pub struct ProviderHits {
    pub module: String,
    pub name: String,
    pub items: Vec<Food>,
    pub error: Option<String>,
}

fn providers(rt: &Runtime) -> Vec<Arc<dyn crate::module::Module>> {
    rt.modules()
        .iter()
        .filter(|m| m.manifest().capabilities.contains(&Capability::FoodSource) && rt.is_enabled(m.manifest().id))
        .cloned()
        .collect()
}

/// Hledání v modulech databází; výsledky, které už jsou ve vlastní databázi (stejný zdroj a id, nebo čárový
/// kód), se vynechají.
pub async fn search_providers(rt: &Arc<Runtime>, q: &str, own: &[Food]) -> Vec<ProviderHits> {
    let mut out = vec![];
    for m in providers(rt) {
        let (id, name) = (m.manifest().id.to_string(), m.manifest().name.to_string());
        let res = tokio::time::timeout(PROVIDER_TIMEOUT, m.food_search(rt.clone(), q.to_string())).await;
        let (items, error) = match res {
            Ok(Ok(items)) => (items, None),
            Ok(Err(e)) => (vec![], Some(format!("{e:#}"))),
            Err(_) => (vec![], Some(crate::tr!("databáze neodpověděla včas").to_string())),
        };
        let items = items
            .into_iter()
            .map(|mut f| {
                f.id.clear();
                if f.source.is_empty() {
                    f.source = id.clone();
                }
                f
            })
            .filter(|f| !own.iter().any(|o| (o.source == f.source && !f.external_id.is_empty() && o.external_id == f.external_id) || (!f.barcode.is_empty() && o.barcode == f.barcode)))
            .collect();
        out.push(ProviderHits { module: id, name, items, error });
    }
    out
}

/// Potravina podle čárového kódu: vlastní databáze, jinak moduly (nalezená se uloží do vlastní databáze).
pub async fn by_barcode(rt: &Arc<Runtime>, code: &str) -> Result<Option<Food>> {
    let code = clean_barcode(code)?;
    if code.is_empty() {
        bail!(crate::tr!("chybí čárový kód"));
    }
    if let Some(f) = load(rt)?.into_iter().find(|f| f.barcode == code) {
        return Ok(Some(f));
    }
    for m in providers(rt) {
        let id = m.manifest().id.to_string();
        if let Ok(Ok(Some(mut f))) = tokio::time::timeout(PROVIDER_TIMEOUT, m.food_barcode(rt.clone(), code.clone())).await {
            f.id.clear();
            if f.source.is_empty() {
                f.source = id;
            }
            if f.barcode.is_empty() {
                f.barcode = code.clone();
            }
            return save(rt, f).map(Some);
        }
    }
    Ok(None)
}

/// Modul, který teď umí přečíst štítek (první zapnutý se schopností `LabelReader`).
fn label_reader(rt: &Runtime) -> Option<Arc<dyn crate::module::Module>> {
    rt.modules()
        .iter()
        .find(|m| m.manifest().capabilities.contains(&Capability::LabelReader) && rt.is_enabled(m.manifest().id) && m.label_ready(rt))
        .cloned()
}

/// Nejvýš dvě fotky (tabulka a přední strana), každá do 4 MB base64.
pub const LABEL_MAX_IMAGES: usize = 2;
pub const LABEL_MAX_IMAGE: usize = 4 << 20;

pub fn check_images(images: &[String]) -> Result<()> {
    if images.is_empty() || images.len() > LABEL_MAX_IMAGES {
        bail!(crate::tr!("pošli jednu nebo dvě fotky štítku"));
    }
    for i in images {
        let ok = ["data:image/jpeg;base64,", "data:image/png;base64,", "data:image/webp;base64,"].iter().any(|p| i.starts_with(p));
        if !ok || i.len() > LABEL_MAX_IMAGE {
            bail!(crate::tr!("fotka musí být JPEG, PNG nebo WebP do 3 MB"));
        }
    }
    Ok(())
}

// ---------- API ----------

fn bad(e: anyhow::Error) -> Response {
    (StatusCode::BAD_REQUEST, Json(json!({ "error": e.to_string() }))).into_response()
}

fn err(e: anyhow::Error) -> Response {
    (StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")).into_response()
}

#[derive(Deserialize)]
struct SearchQ {
    #[serde(default)]
    q: String,
    limit: Option<usize>,
    /// hledat i v modulech databází (výchozí ano)
    external: Option<bool>,
}

#[derive(Serialize)]
struct SearchOut {
    own: Vec<Food>,
    external: Vec<ProviderHits>,
}

async fn search_route(State(rt): State<Arc<Runtime>>, Query(q): Query<SearchQ>) -> Response {
    let own = match load(&rt) {
        Ok(v) => v,
        Err(e) => return err(e),
    };
    let hits = search(&own, &q.q, q.limit.unwrap_or(30).clamp(1, 200));
    let external = if q.external.unwrap_or(true) && q.q.trim().chars().count() >= 3 { search_providers(&rt, &q.q, &own).await } else { vec![] };
    Json(SearchOut { own: hits, external }).into_response()
}

async fn barcode_route(State(rt): State<Arc<Runtime>>, UrlPath(code): UrlPath<String>) -> Response {
    match by_barcode(&rt, &code).await {
        Ok(Some(f)) => Json(f).into_response(),
        Ok(None) => (StatusCode::NOT_FOUND, Json(json!({ "error": crate::tr!("výrobek s tímto kódem se nenašel") }))).into_response(),
        Err(e) => bad(e),
    }
}

#[derive(Serialize)]
struct Saved {
    food: Food,
    warnings: Vec<&'static str>,
}

async fn create_food(State(rt): State<Arc<Runtime>>, Json(mut f): Json<Food>) -> Response {
    f.id.clear();
    match save(&rt, f) {
        Ok(food) => (StatusCode::CREATED, Json(Saved { warnings: check(&food.per100), food })).into_response(),
        Err(e) => bad(e),
    }
}

async fn get_food(State(rt): State<Arc<Runtime>>, UrlPath(id): UrlPath<String>) -> Response {
    match get(&rt, &id) {
        Ok(Some(f)) => Json(Saved { warnings: check(&f.per100), food: f }).into_response(),
        Ok(None) => (StatusCode::NOT_FOUND, crate::tr!("potravina neexistuje")).into_response(),
        Err(e) => err(e),
    }
}

async fn update_food(State(rt): State<Arc<Runtime>>, UrlPath(id): UrlPath<String>, Json(mut f): Json<Food>) -> Response {
    let old = match get(&rt, &id) {
        Ok(Some(o)) => o,
        Ok(None) => return (StatusCode::NOT_FOUND, crate::tr!("potravina neexistuje")).into_response(),
        Err(e) => return err(e),
    };
    // zdroj a id v externí databázi zůstávají
    (f.id, f.source, f.external_id) = (id, old.source, old.external_id);
    match save(&rt, f) {
        Ok(food) => Json(Saved { warnings: check(&food.per100), food }).into_response(),
        Err(e) => bad(e),
    }
}

async fn delete_food(State(rt): State<Arc<Runtime>>, UrlPath(id): UrlPath<String>) -> Response {
    match delete(&rt, &id) {
        Ok(true) => {
            audit("food-delete", &id);
            StatusCode::NO_CONTENT.into_response()
        }
        Ok(false) => (StatusCode::NOT_FOUND, crate::tr!("potravina neexistuje")).into_response(),
        Err(e) => err(e),
    }
}

async fn day_route(State(rt): State<Arc<Runtime>>, UrlPath(date): UrlPath<String>) -> Response {
    match parse_date(&date) {
        Ok(d) => match day(&rt, d) {
            Ok(v) => Json(v).into_response(),
            Err(e) => err(e),
        },
        Err(e) => bad(e),
    }
}

fn write_entry(rt: &Runtime, e: &EntryIn, id: Option<String>) -> Result<Entry> {
    let food = get(rt, &e.food_id)?.ok_or_else(|| anyhow!(crate::tr!("potravina neexistuje")))?;
    let x = entry(e, &food, id)?;
    save_entry(rt, &x)?;
    Ok(x)
}

async fn create_entry(State(rt): State<Arc<Runtime>>, Json(e): Json<EntryIn>) -> Response {
    match write_entry(&rt, &e, None) {
        Ok(x) => (StatusCode::CREATED, Json(x)).into_response(),
        Err(e) => bad(e),
    }
}

async fn update_entry(State(rt): State<Arc<Runtime>>, UrlPath(id): UrlPath<String>, Json(e): Json<EntryIn>) -> Response {
    let exists = rt.store.read(&FOOD_LOG).map(|df| df.is_some_and(|df| col_str(&df, "id").contains(&id)));
    if !matches!(exists, Ok(true)) {
        return (StatusCode::NOT_FOUND, crate::tr!("zápis neexistuje")).into_response();
    }
    match write_entry(&rt, &e, Some(id)) {
        Ok(x) => Json(x).into_response(),
        Err(e) => bad(e),
    }
}

#[derive(Deserialize)]
struct CopyIn {
    from: String,
    #[serde(default)]
    meal: String,
}

async fn copy_route(State(rt): State<Arc<Runtime>>, UrlPath(date): UrlPath<String>, Json(c): Json<CopyIn>) -> Response {
    let res = parse_date(&date).and_then(|to| parse_date(&c.from).and_then(|from| copy_day(&rt, from, to, opt(&c.meal).as_deref())));
    match res {
        Ok(v) => (StatusCode::CREATED, Json(json!({ "copied": v.len() }))).into_response(),
        Err(e) => bad(e),
    }
}

async fn delete_entry(State(rt): State<Arc<Runtime>>, UrlPath(id): UrlPath<String>) -> Response {
    match rt.store.delete_ids(&FOOD_LOG, &[id]) {
        Ok(n) if n > 0 => StatusCode::NO_CONTENT.into_response(),
        Ok(_) => (StatusCode::NOT_FOUND, crate::tr!("zápis neexistuje")).into_response(),
        Err(e) => err(e),
    }
}

async fn label_state(State(rt): State<Arc<Runtime>>) -> Response {
    Json(json!({ "available": label_reader(&rt).is_some() })).into_response()
}

#[derive(Deserialize)]
struct LabelIn {
    images: Vec<String>,
    #[serde(default)]
    barcode: String,
}

#[derive(Serialize)]
struct LabelOut {
    food: Food,
    energy_kj: Option<f64>,
    warnings: Vec<Warning>,
}

async fn label_route(State(rt): State<Arc<Runtime>>, Json(inp): Json<LabelIn>) -> Response {
    if let Err(e) = check_images(&inp.images) {
        return bad(e);
    }
    let Some(m) = label_reader(&rt) else {
        return bad(anyhow!(crate::tr!("čtení štítku není k dispozici: zapni modul AI rozbor a nastav v něm server modelu")));
    };
    audit("food-label", &format!("{} fotek", inp.images.len()));
    match m.food_label(rt.clone(), inp.images).await {
        Ok(r) => {
            let mut food = r.food;
            food.id.clear();
            food.source = SOURCE_LABEL.into();
            food.external_id.clear();
            if let Ok(code) = clean_barcode(&inp.barcode) {
                if !code.is_empty() {
                    food.barcode = code;
                }
            }
            let warnings = label_warnings(&food.per100, r.energy_kj);
            Json(LabelOut { food, energy_kj: r.energy_kj, warnings }).into_response()
        }
        Err(e) => (StatusCode::BAD_GATEWAY, Json(json!({ "error": e.to_string() }))).into_response(),
    }
}

pub fn router(rt: Arc<Runtime>) -> Router {
    Router::new()
        .route("/api/v1/jidlo/hledat", routing::get(search_route))
        .route("/api/v1/jidlo/kod/{code}", routing::get(barcode_route))
        .route("/api/v1/jidlo/potraviny", post(create_food))
        .route("/api/v1/jidlo/potraviny/{id}", routing::get(get_food).put(update_food).delete(delete_food))
        .route("/api/v1/jidlo/den/{date}", routing::get(day_route))
        .route("/api/v1/jidlo/den/{date}/kopirovat", post(copy_route))
        .route("/api/v1/jidlo/stitek", routing::get(label_state).post(label_route).layer(axum::extract::DefaultBodyLimit::max(LABEL_MAX_IMAGES * LABEL_MAX_IMAGE + 4096)))
        .route("/api/v1/jidlo/zapisy", post(create_entry))
        .route("/api/v1/jidlo/zapisy/{id}", put(update_entry).delete(delete_entry))
        .with_state(rt)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    fn n(kcal: f64, p: f64, c: f64, f: f64) -> Nutrients {
        Nutrients { kcal: Some(kcal), protein: Some(p), carbs: Some(c), fat: Some(f), ..Default::default() }
    }

    fn rt(name: &str) -> (Arc<Runtime>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("peaka-food-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        (Runtime::new(Store::open(&dir).unwrap(), vec![]).unwrap(), dir)
    }

    #[test]
    fn hromadne_ulozeni() {
        let (rt, _d) = rt("bulk");
        let f = |ext: &str, kcal: f64| Food { source: "test-db".into(), external_id: ext.into(), kind: "food".into(), name: format!("Potravina {ext}"), per100: n(kcal, 10.0, 20.0, 5.0), ..Default::default() };
        assert_eq!(save_many(&rt, vec![f("1", 165.0), f("2", 150.0), f("2", 150.0)]).unwrap(), Bulk { added: 2, updated: 0 });
        let id = load(&rt).unwrap().into_iter().find(|x| x.external_id == "1").unwrap().id;
        // opakovaný import: aktualizace podle zdroje a id, stejné id potraviny
        assert_eq!(save_many(&rt, vec![f("1", 170.0), f("3", 100.0)]).unwrap(), Bulk { added: 1, updated: 1 });
        let all = load(&rt).unwrap();
        assert_eq!(all.len(), 3);
        let one = all.iter().find(|x| x.external_id == "1").unwrap();
        assert_eq!((one.id.as_str(), one.per100.kcal), (id.as_str(), Some(170.0)));
        // vlastní potravina bez zdroje hromadně ne
        assert!(save_many(&rt, vec![Food { external_id: String::new(), ..f("4", 100.0) }]).is_err());
        assert_eq!(save_many(&rt, vec![]).unwrap(), Bulk::default());
    }

    #[test]
    fn hodnoty_pro_gramy_a_soucet() {
        let rice = n(130.0, 2.7, 28.0, 0.3);
        assert_eq!(rice.for_grams(150.0), Nutrients { kcal: Some(195.0), protein: Some(4.1), carbs: Some(42.0), fat: Some(0.5), ..Default::default() });
        let s = rice.add(&Nutrients { kcal: Some(10.0), fiber: Some(1.0), ..Default::default() });
        assert_eq!((s.kcal, s.fiber, s.salt), (Some(140.0), Some(1.0), None));
    }

    #[test]
    fn kontrola_stitku() {
        assert!(check(&n(130.0, 2.7, 28.0, 0.3)).is_empty());
        assert_eq!(check(&n(400.0, 2.7, 28.0, 0.3)), vec!["energie nesedí na makroživiny"]);
        let bad = Nutrients { sugar: Some(30.0), sat_fat: Some(5.0), ..n(130.0, 2.7, 28.0, 0.3) };
        assert_eq!(check(&bad), vec!["cukry jsou vyšší než sacharidy", "nasycené tuky jsou vyšší než tuky"]);
    }

    #[test]
    fn kontrola_stitku_s_poli() {
        let ok = Nutrients { fiber: Some(0.0), ..n(130.0, 2.7, 28.0, 0.3) };
        assert!(label_warnings(&ok, Some(544.0)).is_empty());
        let w = label_warnings(&ok, Some(300.0));
        assert_eq!((w.len(), w[0].fields.clone()), (1, vec!["kcal"]), "kJ nesedí");
        let bad = Nutrients { sugar: Some(30.0), protein: None, ..n(130.0, 2.7, 28.0, 0.3) };
        let w = label_warnings(&bad, None);
        assert_eq!(w.iter().map(|x| x.message).collect::<Vec<_>>(), ["cukry jsou vyšší než sacharidy", "některá hodnota se ze štítku nepřečetla"]);
        assert_eq!(w[1].fields, ["protein"]);
        assert!(check_images(&["data:image/jpeg;base64,AAAA".into()]).is_ok());
        assert!(check_images(&[]).is_err() && check_images(&["data:text/html;base64,AAAA".into()]).is_err());
        assert!(check_images(&vec!["data:image/png;base64,AA".to_string(); 3]).is_err());
    }

    #[test]
    fn receptura_a_odpar() {
        // 100 g rýže (suchá 350 kcal) + 10 g oleje (900 kcal) → uvařeno 300 g
        let r = recipe_per100(&[(100.0, n(350.0, 7.0, 78.0, 1.0)), (10.0, n(900.0, 0.0, 0.0, 100.0))], Some(300.0)).unwrap();
        assert_eq!((r.kcal, r.fat), (Some(146.7), Some(3.7)));
        let raw = recipe_per100(&[(100.0, n(350.0, 7.0, 78.0, 1.0))], None).unwrap();
        assert_eq!(raw.kcal, Some(350.0));
        assert!(recipe_per100(&[], None).is_err());
    }

    #[test]
    fn kontrola_potraviny_a_kodu() {
        assert_eq!(clean_barcode(" 8594 0011 2345 6 ").unwrap(), "8594001123456");
        assert!(clean_barcode("12345").is_err() && clean_barcode("abcdefgh").is_err());
        let ok = Food { name: " Jogurt ".into(), per100: n(60.0, 4.0, 5.0, 3.0), ..Default::default() };
        assert_eq!(validate(ok.clone()).unwrap().name, "Jogurt");
        assert!(validate(Food { per100: Nutrients { kcal: Some(1200.0), ..ok.per100 }, ..ok.clone() }).is_err());
        assert!(validate(Food { per100: Nutrients::default(), ..ok.clone() }).is_err(), "potravina bez kcal");
        assert!(validate(Food { portions: vec![Portion { name: "kelímek".into(), g: 0.0 }], ..ok }).is_err());
    }

    #[test]
    fn hledani_bez_diakritiky_a_podle_oblibenosti() {
        let f = |id: &str, name: &str, uses| Food { id: id.into(), name: name.into(), uses, ..Default::default() };
        let all = vec![f("a", "Kuřecí prsa", 1), f("b", "Kuřecí stehno", 5), f("c", "Rýže", 0), Food { barcode: "8594001123456".into(), ..f("d", "Tvaroh", 0) }];
        let ids = |v: Vec<Food>| v.into_iter().map(|x| x.id).collect::<Vec<_>>();
        assert_eq!(ids(search(&all, "kureci", 10)), ["b", "a"]);
        assert_eq!(ids(search(&all, "ryze", 10)), ["c"]);
        assert_eq!(ids(search(&all, "8594001123456", 10)), ["d"]);
        let recent: Vec<Food> = all.iter().cloned().map(|mut f| {
            f.last = if f.id == "a" { "2027-03-02T08:00:00".into() } else { "2027-03-01T08:00:00".into() };
            f
        }).collect();
        assert_eq!(ids(search(&recent, "", 10)), ["a", "b"], "prázdný dotaz = naposledy zapsané");
    }

    #[test]
    fn ulozeni_prevzeti_zapis_a_den() {
        let (rt, dir) = rt("den");
        let yog = save(&rt, Food { name: "Jogurt bílý".into(), per100: n(60.0, 4.0, 5.0, 3.0), portions: vec![Portion { name: "kelímek".into(), g: 150.0 }], ..Default::default() }).unwrap();
        assert!(yog.id.starts_with("own:") && yog.kind == "food");
        // převzatá z databáze se stejným kódem se nezdvojí
        let ext = Food { source: "off".into(), external_id: "8594001123456".into(), barcode: "8594001123456".into(), name: "Müsli".into(), per100: n(380.0, 9.0, 60.0, 10.0), ..Default::default() };
        let a = save(&rt, ext.clone()).unwrap();
        let b = save(&rt, ext).unwrap();
        assert_eq!((a.id.as_str(), b.id.as_str()), ("off:8594001123456", "off:8594001123456"));
        assert_eq!(load(&rt).unwrap().len(), 2);
        // receptura ze surovin
        let bowl = save(&rt, Food { kind: "recipe".into(), name: "Snídaňová miska".into(), ingredients: vec![Ingredient { food_id: yog.id.clone(), g: 150.0, name: String::new() }, Ingredient { food_id: a.id.clone(), g: 50.0, name: String::new() }], ..Default::default() }).unwrap();
        assert_eq!(bowl.per100.kcal, Some(((90.0 + 190.0) / 200.0 * 100.0f64 * 10.0).round() / 10.0));
        assert_eq!(bowl.ingredients[0].name, "Jogurt bílý");
        // zápis porcí a gramy
        let e1 = write_entry(&rt, &EntryIn { date: "2027-03-01".into(), meal: "breakfast".into(), food_id: yog.id.clone(), portion: "kelímek".into(), count: Some(2.0), ..Default::default() }, None).unwrap();
        assert_eq!((e1.grams, e1.portion.as_str(), e1.n.kcal), (300.0, "2 × kelímek", Some(180.0)));
        write_entry(&rt, &EntryIn { date: "2027-03-01".into(), time: "10:30".into(), meal: "snack".into(), food_id: a.id.clone(), grams: Some(40.0), ..Default::default() }, None).unwrap();
        assert!(write_entry(&rt, &EntryIn { date: "2027-03-01".into(), meal: "brunch".into(), food_id: a.id.clone(), grams: Some(40.0), ..Default::default() }, None).is_err());
        let d = day(&rt, parse_date("2027-03-01").unwrap()).unwrap();
        assert_eq!(d.meals.iter().map(|m| m.entries.len()).collect::<Vec<_>>(), [1, 0, 0, 1]);
        assert_eq!(d.total.kcal, Some(180.0 + 152.0));
        // úprava potraviny nepřepíše historii; oblíbenost roste
        save(&rt, Food { per100: n(70.0, 4.0, 6.0, 3.5), ..get(&rt, &yog.id).unwrap().unwrap() }).unwrap();
        assert_eq!(entries(&rt, "2027-03-01", "2027-03-01").unwrap()[0].n.kcal, Some(180.0));
        assert_eq!(get(&rt, &yog.id).unwrap().unwrap().uses, 1);
        // včerejší snídaně do dneška
        let d2 = parse_date("2027-03-02").unwrap();
        assert_eq!(copy_day(&rt, parse_date("2027-03-01").unwrap(), d2, Some("breakfast")).unwrap().len(), 1);
        let today = day(&rt, d2).unwrap();
        assert_eq!((today.meals[0].entries.len(), today.total.kcal), (1, Some(180.0)));
        assert!(copy_day(&rt, d2, d2, None).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    struct FakeDb;
    static FAKE: crate::module::Manifest = crate::module::Manifest {
        id: "fake-db",
        name: "Falešná databáze",
        description: "",
        version: 1,
        capabilities: &[Capability::FoodSource],
        config: &[],
        permissions: &[],
        nav: &[],
        default_enabled: true,
    };
    impl crate::module::Module for FakeDb {
        fn manifest(&self) -> &'static crate::module::Manifest {
            &FAKE
        }
        fn food_search(&self, _rt: Arc<Runtime>, q: String) -> crate::jobs::BoxFuture<Result<Vec<Food>>> {
            Box::pin(async move {
                Ok(vec![
                    Food { external_id: "1".into(), barcode: "4000000000001".into(), name: format!("{q} bio"), per100: n(50.0, 3.0, 5.0, 2.0), ..Default::default() },
                    Food { external_id: "2".into(), name: format!("{q} light"), per100: n(40.0, 3.0, 4.0, 1.0), ..Default::default() },
                ])
            })
        }
        fn food_barcode(&self, _rt: Arc<Runtime>, code: String) -> crate::jobs::BoxFuture<Result<Option<Food>>> {
            Box::pin(async move { Ok((code == "4000000000001").then(|| Food { external_id: "1".into(), name: "Kefír bio".into(), per100: n(50.0, 3.0, 5.0, 2.0), ..Default::default() })) })
        }
    }

    #[tokio::test]
    async fn databaze_z_modulu() {
        let dir = std::env::temp_dir().join(format!("peaka-food-db-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let rt = Runtime::with_env(Store::open(&dir).unwrap(), vec![Arc::new(FakeDb)], Box::new(|_| None)).unwrap();
        let hits = search_providers(&rt, "Kefír", &[]).await;
        assert_eq!((hits.len(), hits[0].module.as_str(), hits[0].items.len()), (1, "fake-db", 2));
        assert_eq!((hits[0].items[0].source.as_str(), hits[0].items[0].id.as_str()), ("fake-db", ""), "neuložené");
        // podle kódu: z modulu, uloží se do vlastní databáze
        let f = by_barcode(&rt, "4000000000001").await.unwrap().unwrap();
        assert_eq!((f.id.as_str(), f.barcode.as_str()), ("fake-db:1", "4000000000001"));
        assert!(by_barcode(&rt, "4000000000002").await.unwrap().is_none());
        // co už je ve vlastní databázi, se z výsledků modulu vynechá
        let own = load(&rt).unwrap();
        let again = search_providers(&rt, "Kefír", &own).await;
        assert_eq!(again[0].items.iter().map(|f| f.external_id.as_str()).collect::<Vec<_>>(), ["2"]);
        let _ = std::fs::remove_dir_all(dir);
    }
}
