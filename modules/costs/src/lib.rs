//! Modul `costs` (#26): náklady na trénink po měsících a za rok.
//!
//! Čte kanonickou tabulku `expenses` (platby z tabulky trenérky přes modul `sheet`) a umí ručně
//! zapsat další výdaje (vybavení, startovné…) se zdrojem `costs`. Mazat jde jen tyto vlastní záznamy;
//! cizí zdroje si spravuje jejich modul.
use anyhow::{bail, Result};
use axum::{
    extract::{Path as UrlPath, Query, State},
    http::StatusCode,
    response::{IntoResponse, Json, Response},
    routing::get, Router,
};
use chrono::{Datelike, Local, NaiveDate};
use polars::prelude::*;
use peaka_core::{
    audit::audit,
    module::{Capability, ConfigField, Manifest, Module, NavEntry},
    runtime::Runtime,
    schema::{record_id, ACTIVITIES, DEFAULT_ATHLETE, EXPENSES},
    web::{col_f64, col_str},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

pub const ID: &str = "costs";

static MANIFEST: Manifest = Manifest {
    id: ID,
    name: peaka_core::tr!("Náklady"),
    description: peaka_core::tr!("Náklady na trénink po měsících a za rok (platby z tabulky trenérky a ručně zapsané vybavení, startovné…)."),
    version: 1,
    capabilities: &[Capability::View],
    config: &[ConfigField {
        key: "currency",
        label: peaka_core::tr!("Měna (kód ISO 4217, např. CZK, EUR, USD)"),
        env: "COSTS_CURRENCY",
        secret: false,
        required: false,
        default: Some(DEFAULT_CURRENCY),
    }],
    permissions: &["costs:read", "costs:write"],
    nav: &[NavEntry { label: peaka_core::tr!("Náklady"), path: "", place: peaka_core::module::NavPlace::Analysis, icon: "wallet" }],
    default_enabled: true,
};

/// Kategorie výdajů: první tři plní modul `sheet`, ostatní jdou zapsat ručně.
pub const CATEGORIES: &[(&str, &str)] = &[
    ("plan", peaka_core::tr!("tréninkový plán")),
    ("osobni-trenink", peaka_core::tr!("osobní tréninky")),
    ("vyziva", peaka_core::tr!("výživa")),
    ("vybaveni", peaka_core::tr!("vybavení")),
    ("startovne", peaka_core::tr!("startovné")),
    ("cestovne", peaka_core::tr!("cestovné a ubytování")),
    // fyzioterapie, masáže, sportovní lékař, vyšetření, regenerace (#253)
    ("zdravi", peaka_core::tr!("zdraví a regenerace")),
    ("jine", peaka_core::tr!("jiné")),
];
const MANUAL_CATEGORIES: &[&str] = &["vybaveni", "startovne", "cestovne", "vyziva", "zdravi", "jine"];

/// Měna, když v nastavení modulu žádná není (platby z tabulky trenérky jsou v korunách).
pub const DEFAULT_CURRENCY: &str = "CZK";

/// Platný kód měny (tři písmena ISO 4217, velkými) z nastavení, jinak [`DEFAULT_CURRENCY`] (#225).
pub fn currency_code(v: Option<&str>) -> String {
    let c = v.unwrap_or("").trim().to_uppercase();
    if c.len() == 3 && c.chars().all(|ch| ch.is_ascii_uppercase()) { c } else { DEFAULT_CURRENCY.into() }
}

/// Měna sportovce podle nastavení modulu.
pub fn currency(rt: &Runtime) -> String {
    currency_code(rt.config(ID).get("currency"))
}

fn label(cat: &str) -> String {
    CATEGORIES.iter().find(|(k, _)| *k == cat).map(|(_, l)| l.to_string()).unwrap_or_else(|| cat.to_string())
}

/// Jeden výdaj z tabulky `expenses`.
#[derive(Debug, Clone, PartialEq)]
pub struct Expense {
    pub id: String,
    pub source: String,
    pub date: NaiveDate,
    pub category: String,
    pub amount: f64,
    pub currency: String,
    pub note: String,
}

pub fn load(rt: &Runtime) -> Result<Vec<Expense>> {
    let Some(df) = rt.store.read(&EXPENSES)? else {
        return Ok(vec![]);
    };
    let (ids, src, date, cat, cur, note) = (
        col_str(&df, "id"),
        col_str(&df, "source"),
        col_str(&df, "date"),
        col_str(&df, "category"),
        col_str(&df, "currency"),
        col_str(&df, "note"),
    );
    let amount = col_f64(&df, "amount");
    let mut out = vec![];
    for i in 0..df.height() {
        // chybějící datum nebo částka = výdaj nejde zařadit, přeskočí se
        let (Ok(d), Some(a)) = (NaiveDate::parse_from_str(date[i].get(..10).unwrap_or(""), "%Y-%m-%d"), amount[i]) else {
            continue;
        };
        out.push(Expense {
            id: ids[i].clone(),
            source: src[i].clone(),
            date: d,
            category: if cat[i].is_empty() { "jine".into() } else { cat[i].clone() },
            amount: a,
            currency: if cur[i].is_empty() { "CZK".into() } else { cur[i].to_uppercase() },
            note: note[i].clone(),
        });
    }
    out.sort_by(|a, b| a.date.cmp(&b.date).then(a.id.cmp(&b.id)));
    Ok(out)
}

/// Souhrn roku v měně sportovce: kategorie × měsíc. Výdaje v jiné měně se nesčítají, jen spočítají
/// (bez převodních kurzů).
#[derive(Debug, Default, PartialEq)]
pub struct Summary {
    pub by_cat: BTreeMap<String, [f64; 12]>,
    pub total: f64,
    pub unpaid: f64,
    pub other_currency: usize,
}

pub fn summary(ex: &[Expense], year: i32, currency: &str) -> Summary {
    let mut s = Summary::default();
    for e in ex.iter().filter(|e| e.date.year() == year) {
        if e.currency != currency {
            s.other_currency += 1;
            continue;
        }
        s.by_cat.entry(e.category.clone()).or_insert([0.0; 12])[e.date.month0() as usize] += e.amount;
        s.total += e.amount;
        // modul sheet značí zaplacené platby poznámkou „zaplaceno“; ruční zápis je zaplacený vždy
        if e.source == "sheet" && e.note != "zaplaceno" {
            s.unpaid += e.amount;
        }
    }
    s
}

pub fn month_totals(s: &Summary) -> [f64; 12] {
    let mut m = [0.0; 12];
    for row in s.by_cat.values() {
        for (i, v) in row.iter().enumerate() {
            m[i] += v;
        }
    }
    m
}

/// Řádek ručně zapsaného výdaje z formuláře, v měně sportovce.
pub fn manual_row(f: &BTreeMap<String, String>, nonce: &str, currency: &str) -> Result<DataFrame> {
    let get = |k: &str| f.get(k).map(|s| s.trim()).unwrap_or("");
    let Ok(date) = NaiveDate::parse_from_str(get("date"), "%Y-%m-%d") else { bail!(peaka_core::tr!("chybí datum")) };
    let cat = get("category");
    if !MANUAL_CATEGORIES.contains(&cat) {
        bail!(peaka_core::tr!("neznámá kategorie"));
    }
    let amount: f64 = match get("amount").replace([' ', '\u{a0}'], "").replace(',', ".").parse() {
        Ok(a) if a > 0.0 && a < 10_000_000.0 => a,
        _ => bail!(peaka_core::tr!("částka musí být kladné číslo")),
    };
    let note = get("note");
    if note.chars().count() > 200 {
        bail!(peaka_core::tr!("poznámka je delší než 200 znaků"));
    }
    let ext = format!("{date}:{nonce}");
    Ok(df!(
        "id" => [record_id(ID, &ext)], "athlete_id" => [DEFAULT_ATHLETE], "source" => [ID], "external_id" => [ext],
        "date" => [date.to_string()], "category" => [cat], "amount" => [amount], "currency" => [currency],
        "note" => [(!note.is_empty()).then_some(note)]
    )?)
}

/// Opravený ručně zapsaný výdaj (#254): stejná validace jako zápis, stejné `id` a měna záznamu.
/// Platby z tabulky trenérky (zdroj `sheet`) se opravují v tabulce, další import by změnu přepsal.
pub fn edited_row(f: &BTreeMap<String, String>, id: &str, currency: &str) -> Result<DataFrame> {
    let Some(ext) = id.strip_prefix(&format!("{ID}:")).filter(|e| !e.is_empty()) else {
        bail!(peaka_core::tr!("Upravit jde jen ručně zapsaný výdaj."))
    };
    let mut row = manual_row(f, "", currency)?;
    row.with_column(Column::new("id".into(), [id]))?;
    row.with_column(Column::new("external_id".into(), [ext]))?;
    Ok(row)
}

fn form_of(v: &serde_json::Value) -> BTreeMap<String, String> {
    v.as_object()
        .map(|o| {
            o.iter()
                .map(|(k, v)| (k.clone(), v.as_str().map(str::to_string).unwrap_or_else(|| if v.is_null() { String::new() } else { v.to_string() })))
                .collect()
        })
        .unwrap_or_default()
}

#[derive(serde::Deserialize)]
struct YearQuery {
    rok: Option<i32>,
}

#[derive(serde::Serialize)]
pub struct CategoryRow {
    pub key: String,
    pub label: String,
    /// Pořadí kategorie v `CATEGORIES` (stálá barva ve webu, ne podle velikosti).
    pub slot: usize,
    pub months: [f64; 12],
    pub total: f64,
}

/// Položka seznamu výdajů roku (z tabulky trenérky i ruční, #255).
#[derive(serde::Serialize)]
pub struct Item {
    pub id: String,
    pub date: String,
    pub category: String,
    pub label: String,
    pub slot: usize,
    pub amount: f64,
    pub currency: String,
    pub note: String,
    pub source: String,
    /// Ručně zapsaný výdaj: jde upravit a smazat (#254).
    pub editable: bool,
    /// Platba z tabulky bez „zaplaceno“.
    pub unpaid: bool,
}

/// Cena tréninku za rok (#255): z běhů a proběhlých závodů v Peace.
#[derive(serde::Serialize, Default, Debug, PartialEq)]
pub struct Training {
    pub km: f64,
    pub runs: usize,
    pub races: usize,
    /// Startovné a cestovné za rok (v měně sportovce).
    pub race_costs: f64,
}

/// Data stránky pro webovou aplikaci (`GET /m/costs/data?rok=`).
#[derive(serde::Serialize)]
pub struct Data {
    pub year: i32,
    pub years: Vec<i32>,
    /// Součet za každý rok (v měně sportovce), od nejstaršího.
    pub year_totals: Vec<(i32, f64)>,
    /// Měna součtů a ručního zápisu (ISO 4217).
    pub currency: String,
    pub total: f64,
    pub prev_total: f64,
    /// Letos do dneška a loni do stejného dne (u minulého roku celý rok).
    pub to_date: f64,
    pub prev_to_date: f64,
    pub unpaid: f64,
    pub other_currency: usize,
    pub months: [f64; 12],
    pub prev_months: [f64; 12],
    pub categories: Vec<CategoryRow>,
    pub items: Vec<Item>,
    pub manual_categories: Vec<(&'static str, String)>,
    pub training: Training,
    pub can_write: bool,
}

/// Pořadí kategorie (stálá barva); neznámá kategorie = „jiné“.
pub fn slot(cat: &str) -> usize {
    CATEGORIES.iter().position(|(k, _)| *k == cat).unwrap_or(CATEGORIES.len() - 1)
}

fn total_until(ex: &[Expense], year: i32, until: Option<NaiveDate>, currency: &str) -> f64 {
    ex.iter()
        .filter(|e| e.date.year() == year && e.currency == currency && until.is_none_or(|u| e.date <= u))
        .map(|e| e.amount)
        .sum()
}

pub fn data(ex: &[Expense], year: Option<i32>, today: NaiveDate, currency: &str) -> Data {
    let this_year = today.year();
    let mut years: BTreeSet<i32> = ex.iter().map(|e| e.date.year()).collect();
    years.insert(this_year);
    let year = year.filter(|y| years.contains(y)).unwrap_or(this_year);
    let s = summary(ex, year, currency);
    let prev = summary(ex, year - 1, currency);
    // srovnání ke stejnému dni: jen u letoška (29. 2. → 28. 2.)
    let (until, prev_until) = if year == this_year {
        let p = today.with_year(year - 1).or_else(|| today.pred_opt()?.with_year(year - 1));
        (Some(today), p)
    } else {
        (None, None)
    };
    let mut categories: Vec<CategoryRow> = s
        .by_cat
        .iter()
        .map(|(k, m)| CategoryRow { key: k.clone(), label: label(k), slot: slot(k), months: *m, total: m.iter().sum() })
        .collect();
    categories.sort_by(|a, b| a.slot.cmp(&b.slot).then(a.key.cmp(&b.key)));
    Data {
        year,
        year_totals: years.iter().map(|y| (*y, summary(ex, *y, currency).total)).collect(),
        years: years.into_iter().collect(),
        currency: currency.to_string(),
        total: s.total,
        prev_total: prev.total,
        to_date: total_until(ex, year, until, currency),
        prev_to_date: total_until(ex, year - 1, prev_until, currency),
        unpaid: s.unpaid,
        other_currency: s.other_currency,
        months: month_totals(&s),
        prev_months: month_totals(&prev),
        categories,
        items: ex
            .iter()
            .filter(|e| e.date.year() == year)
            .rev()
            .map(|e| Item {
                id: e.id.clone(),
                date: e.date.to_string(),
                category: e.category.clone(),
                label: label(&e.category),
                slot: slot(&e.category),
                amount: e.amount,
                currency: e.currency.clone(),
                note: e.note.clone(),
                source: e.source.clone(),
                editable: e.source == ID,
                unpaid: e.source == "sheet" && e.note != "zaplaceno",
            })
            .collect(),
        manual_categories: MANUAL_CATEGORIES.iter().map(|c| (*c, label(c))).collect(),
        training: Training { race_costs: ["startovne", "cestovne"].iter().filter_map(|c| s.by_cat.get(*c)).flatten().sum(), ..Training::default() },
        can_write: peaka_core::auth::may("costs:write"),
    }
}

/// Běhy (km, počet) a proběhlé závody roku z jádra; chybějící tabulky = nuly.
pub fn training(rt: &Runtime, year: i32, today: NaiveDate) -> Result<(f64, usize, usize)> {
    let y = year.to_string();
    let (mut km, mut runs, mut races) = (0.0, 0, 0);
    if let Some(df) = rt.store.read(&ACTIVITIES)? {
        let (date, typ, dist) = (col_str(&df, "date"), col_str(&df, "type"), col_f64(&df, "distance_m"));
        for i in 0..df.height() {
            if date[i].starts_with(&y) && typ[i].contains("running") {
                runs += 1;
                km += dist[i].unwrap_or(0.0) / 1000.0;
            }
        }
    }
    if let Some(df) = peaka_core::calendar::races(rt)? {
        let t = today.to_string();
        races = col_str(&df, "date").iter().filter(|d| d.starts_with(&y) && d.get(..10).is_some_and(|d| d <= t.as_str())).count();
    }
    Ok((km, runs, races))
}

async fn data_route(State(rt): State<Arc<Runtime>>, Query(q): Query<YearQuery>) -> Response {
    match load(&rt) {
        Ok(ex) => {
            let today = Local::now().date_naive();
            let mut d = data(&ex, q.rok, today, &currency(&rt));
            match training(&rt, d.year, today) {
                Ok((km, runs, races)) => (d.training.km, d.training.runs, d.training.races) = (km, runs, races),
                Err(e) => tracing::warn!("náklady: aktivity a závody nejdou načíst: {e:#}"),
            }
            Json(d).into_response()
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")).into_response(),
    }
}

fn json_err(msg: String) -> Response {
    (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": msg }))).into_response()
}

/// Zápis výdaje z webové aplikace (JSON se stejnými poli jako formulář).
async fn data_create(State(rt): State<Arc<Runtime>>, Json(v): Json<serde_json::Value>) -> Response {
    let f = form_of(&v);
    let nonce = format!("{:x}", Local::now().timestamp_nanos_opt().unwrap_or_default());
    match manual_row(&f, &nonce, &currency(&rt)).and_then(|row| rt.store.upsert(&EXPENSES, row)) {
        Ok(_) => {
            audit("costs-create", f.get("category").map(String::as_str).unwrap_or(""));
            StatusCode::CREATED.into_response()
        }
        Err(e) => json_err(e.to_string()),
    }
}

/// Úprava ručně zapsaného výdaje (`PUT /m/costs/data/{id}`, #254).
async fn data_update(State(rt): State<Arc<Runtime>>, UrlPath(id): UrlPath<String>, Json(v): Json<serde_json::Value>) -> Response {
    if !id.starts_with(&format!("{ID}:")) {
        return json_err(peaka_core::tr!("Upravit jde jen ručně zapsaný výdaj.").into());
    }
    let current = match load(&rt) {
        Ok(ex) => ex.into_iter().find(|e| e.id == id),
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")).into_response(),
    };
    let Some(current) = current else {
        return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": peaka_core::tr!("Výdaj nenalezen.") }))).into_response();
    };
    // měna zůstává z původního záznamu (load ji vždy vyplní)
    match edited_row(&form_of(&v), &id, &current.currency).and_then(|row| rt.store.upsert(&EXPENSES, row)) {
        Ok(_) => {
            audit("costs-update", &id);
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => json_err(e.to_string()),
    }
}

async fn data_delete(State(rt): State<Arc<Runtime>>, UrlPath(id): UrlPath<String>) -> Response {
    if !id.starts_with(&format!("{ID}:")) {
        return json_err(peaka_core::tr!("Smazat jde jen ručně zapsaný výdaj.").into());
    }
    match rt.store.delete_ids(&EXPENSES, std::slice::from_ref(&id)) {
        Ok(_) => {
            audit("costs-delete", &id);
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")).into_response(),
    }
}

pub struct Costs;

impl Module for Costs {
    fn manifest(&self) -> &'static Manifest {
        &MANIFEST
    }

    fn router(&self, rt: Arc<Runtime>) -> Option<Router> {
        Some(
            Router::new()
                .route("/data", get(data_route).post(data_create))
                .route("/data/{id}", axum::routing::put(data_update).delete(data_delete))
                .with_state(rt),
        )
    }

}

#[cfg(test)]
mod tests {
    use super::*;
    use peaka_core::store::Store;

    fn rt(name: &str) -> (Arc<Runtime>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("peaka-costs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let rt = Runtime::with_env(Store::open(&dir).unwrap(), vec![Arc::new(Costs)], Box::new(|_| None)).unwrap();
        (rt, dir)
    }

    fn form(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn mena() {
        assert_eq!(currency_code(None), "CZK");
        assert_eq!(currency_code(Some(" eur ")), "EUR");
        assert_eq!(currency_code(Some("€")), "CZK", "jen kód ISO 4217");
        assert_eq!(currency_code(Some("EURO")), "CZK");
        let (rt, dir) = rt("mena");
        assert_eq!(currency(&rt), "CZK", "bez nastavení koruny");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn uprava_vydaje() {
        let f = form(&[("date", "2026-06-01"), ("category", "zdravi"), ("amount", "1200"), ("note", "masáž")]);
        let r = edited_row(&f, "costs:2026-03-14:a1", "EUR").unwrap();
        assert_eq!((col_str(&r, "id"), col_str(&r, "external_id")), (vec!["costs:2026-03-14:a1".to_string()], vec!["2026-03-14:a1".to_string()]));
        assert_eq!((col_str(&r, "date"), col_f64(&r, "amount"), col_str(&r, "currency")), (vec!["2026-06-01".to_string()], vec![Some(1200.0)], vec!["EUR".to_string()]));
        assert!(edited_row(&f, "sheet:2026-03-14", "CZK").is_err(), "platbu z tabulky jde opravit jen v tabulce");
        assert!(edited_row(&f, "costs:", "CZK").is_err());
        assert!(edited_row(&form(&[("date", "2026-06-01"), ("category", "zdravi"), ("amount", "0")]), "costs:x", "CZK").is_err());
    }

    #[test]
    fn rucni_zapis() {
        let r =
            manual_row(&form(&[("date", "2026-03-14"), ("category", "vybaveni"), ("amount", "3 490,50"), ("note", "boty")]), "a1", "EUR").unwrap();
        assert_eq!(col_str(&r, "id"), ["costs:2026-03-14:a1"]);
        assert_eq!(col_f64(&r, "amount"), [Some(3490.5)]);
        assert_eq!(col_str(&r, "currency"), ["EUR"], "ruční zápis v měně sportovce");
        let r = manual_row(&form(&[("date", "2026-05-02"), ("category", "zdravi"), ("amount", "900"), ("note", "fyzioterapie")]), "a2", "CZK").unwrap();
        assert_eq!((col_str(&r, "category"), label("zdravi")), (vec!["zdravi".to_string()], "zdraví a regenerace".to_string()));
        assert!(manual_row(&form(&[("date", "2026-03-14"), ("category", "plan"), ("amount", "1")]), "x", "CZK").is_err());
        assert!(manual_row(&form(&[("date", "2026-03-14"), ("category", "jine"), ("amount", "-5")]), "x", "CZK").is_err());
        assert!(manual_row(&form(&[("date", "14.3."), ("category", "jine"), ("amount", "5")]), "x", "CZK").is_err());
    }

    #[test]
    fn souhrn_roku() {
        let (rt, dir) = rt("souhrn");
        let sheet = df!(
            "id" => ["sheet:2026-01:plan", "sheet:2026-02:plan", "sheet:2026-02:vyziva", "sheet:2025-12:plan", "sheet:x"],
            "athlete_id" => [1i64; 5], "source" => ["sheet"; 5],
            "date" => [Some("2026-01-01"), Some("2026-02-01"), Some("2026-02-01"), Some("2025-12-01"), None],
            "category" => ["plan", "plan", "vyziva", "plan", "plan"],
            "amount" => [1500.0, 1500.0, 900.0, 1400.0, 5.0],
            "currency" => [Some("CZK"), None, Some("CZK"), Some("CZK"), Some("CZK")],
            "note" => [Some("zaplaceno"), None, Some("zaplaceno"), Some("zaplaceno"), None]
        )
        .unwrap();
        rt.store.upsert(&EXPENSES, sheet).unwrap();
        rt.store
            .upsert(&EXPENSES, manual_row(&form(&[("date", "2026-02-10"), ("category", "startovne"), ("amount", "650")]), "n", "CZK").unwrap())
            .unwrap();
        let eur = df!("id" => ["costs:e"], "athlete_id" => [1i64], "source" => ["costs"], "date" => ["2026-05-01"],
            "category" => ["startovne"], "amount" => [40.0], "currency" => ["eur"])
        .unwrap();
        rt.store.upsert(&EXPENSES, eur).unwrap();

        let ex = load(&rt).unwrap();
        assert_eq!(ex.len(), 6, "řádek bez data se přeskočí");
        let s = summary(&ex, 2026, "CZK");
        assert_eq!(s.total, 4550.0);
        assert_eq!(s.unpaid, 1500.0, "únorový plán bez „zaplaceno“");
        assert_eq!(s.other_currency, 1);
        assert_eq!(s.by_cat["plan"][1], 1500.0);
        assert_eq!(month_totals(&s)[1], 3050.0);
        assert_eq!(summary(&ex, 2025, "CZK").total, 1400.0);
        // v eurech se sečte jen eurový výdaj, koruny jsou „v jiné měně“
        let e = summary(&ex, 2026, "EUR");
        assert_eq!((e.total, e.other_currency), (40.0, 4));
        let day = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap();
        let d = data(&ex, Some(2026), day("2027-03-01"), "CZK");
        assert_eq!((d.year, d.years.clone(), d.total, d.prev_total), (2026, vec![2025, 2026, 2027], 4550.0, 1400.0));
        assert_eq!((d.to_date, d.prev_to_date), (4550.0, 1400.0), "minulý rok: celé roky");
        assert_eq!(d.year_totals, [(2025, 1400.0), (2026, 4550.0), (2027, 0.0)]);
        assert_eq!(d.prev_months[11], 1400.0);
        assert_eq!(d.items.len(), 5, "všechny výdaje roku včetně tabulky");
        assert_eq!(d.items.iter().filter(|i| i.editable).count(), 2, "ručně zapsané");
        assert_eq!(d.items.iter().filter(|i| i.unpaid).map(|i| i.id.as_str()).collect::<Vec<_>>(), ["sheet:2026-02:plan"]);
        assert_eq!(d.categories.iter().map(|c| c.key.as_str()).collect::<Vec<_>>(), ["plan", "vyziva", "startovne"], "stálé pořadí kategorií");
        assert_eq!(d.training.race_costs, 650.0, "startovné v CZK");
        // letos ke stejnému dni: 2026-02-05 → únorové výdaje po 5. 2. ještě nejsou, loni do 5. 2.
        let n = data(&ex, None, day("2026-02-05"), "CZK");
        assert_eq!((n.year, n.to_date, n.prev_to_date), (2026, 3900.0, 0.0));
        assert_eq!(d.categories.iter().find(|c| c.key == "plan").map(|c| c.total), Some(3000.0));
        assert_eq!(d.currency, "CZK");
        assert_eq!(data(&ex, Some(1990), day("2027-03-01"), "CZK").year, 2027, "neznámý rok = letošní");
        assert_eq!(
            d.items.iter().filter(|i| i.editable).map(|i| i.currency.as_str()).collect::<Vec<_>>(),
            ["EUR", "CZK"],
            "vlastní výdaje všechny, každý ve své měně"
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
