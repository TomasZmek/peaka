//! Modul `openfoodfacts`: databáze potravin Open Food Facts (#346).
//!
//! Otevřená databáze výrobků (licence ODbL) bez klíče. Peaka se ptá jen na to, co uživatel hledá: výrobek podle
//! čárového kódu (API v2 `/api/v2/product/{kód}`) a hledání podle názvu (služba Search-a-licious, #367; staré
//! `/cgi/search.pl` OFF vypnuli a odpovídá 503, zůstává jen jako záloha pro vlastní instance). Co se z výsledků
//! použije, uloží jádro do vlastní databáze (#344), takže příště se to najde bez sítě. Pravidla OFF: vlastní
//! User-Agent s názvem aplikace, hledání nejvýš 10 dotazů za minutu (odpovědi se proto drží hodinu v paměti),
//! výrobky 100 za minutu. Odpovědi nejsou garantované: hodnoty se čtou defenzivně (číslo i text, kJ místo kcal,
//! sodík místo soli) a nesmyslné se zahodí.
use anyhow::{bail, Result};
use peaka_core::{
    food::{self, Food, Nutrients, Portion},
    jobs::BoxFuture,
    module::{Capability, ConfigField, Manifest, Module, ModuleConfig},
    runtime::Runtime,
};
use serde_json::Value;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

pub const ID: &str = "openfoodfacts";
pub const DEFAULT_URL: &str = "https://world.openfoodfacts.org";
const USER_AGENT: &str = concat!("Peaka/", env!("CARGO_PKG_VERSION"), " (self-hosted; +https://github.com/tomaszmek/peaka)");
/// Pole, která se z OFF stahují (menší odpověď).
const FIELDS: &str = "code,product_name,product_name_cs,product_name_en,generic_name,brands,quantity,product_quantity,product_quantity_unit,serving_size,serving_quantity,nutriments";
const CACHE_TTL: Duration = Duration::from_secs(3600);
const CACHE_MAX: usize = 300;
const PAGE_SIZE: usize = 20;
/// Hledání podle názvu u veřejných OFF (#367): produkční Search-a-licious, pak testovací (má novější index,
/// bez záruky dostupnosti). Vlastní adresa: `OFF_SEARCH_URL`.
const SEARCH_SERVICES: &[&str] = &["https://search.openfoodfacts.org", "https://search.openfoodfacts.net"];
/// Jeden dotaz hledání nesmí spotřebovat celý limit jádra (8 s) pro poskytovatele.
const SEARCH_TIMEOUT: Duration = Duration::from_secs(3);
/// Kolik výsledků bez hodnot se doplní z detailu výrobku.
const FILL_MAX: usize = 10;

static MANIFEST: Manifest = Manifest {
    id: ID,
    name: peaka_core::tr!("Open Food Facts"),
    description: peaka_core::tr!("Otevřená databáze potravin pro Jídelníček: hledání podle názvu a čárového kódu, bez klíče. Použité výrobky se uloží do vlastní databáze."),
    version: 1,
    capabilities: &[Capability::FoodSource],
    config: &[
        ConfigField {
            key: "url",
            label: peaka_core::tr!("Adresa Open Food Facts (např. https://cz.openfoodfacts.org pro české výrobky napřed)"),
            env: "OFF_URL",
            secret: false,
            required: true,
            default: Some(DEFAULT_URL),
        },
        ConfigField {
            key: "lang",
            label: peaka_core::tr!("Jazyk názvů výrobků (cs, en…)"),
            env: "OFF_LANG",
            secret: false,
            required: true,
            default: Some("cs"),
        },
        ConfigField {
            key: "search_url",
            label: peaka_core::tr!("Adresa hledání podle názvu (Search-a-licious); prázdné = služba Open Food Facts"),
            env: "OFF_SEARCH_URL",
            secret: false,
            required: false,
            default: None,
        },
    ],
    permissions: &[],
    nav: &[],
    default_enabled: true,
};

pub struct OpenFoodFacts(Arc<Client>);

/// Klient OFF s mezipamětí hledání.
pub struct Client {
    http: reqwest::Client,
    cache: Mutex<HashMap<String, (Instant, Vec<Food>)>>,
}

impl Client {
    pub fn new() -> Result<Self> {
        Ok(Client { http: reqwest::Client::builder().user_agent(USER_AGENT).timeout(Duration::from_secs(7)).build()?, cache: Mutex::default() })
    }
}

impl OpenFoodFacts {
    pub fn new() -> Result<Self> {
        Ok(OpenFoodFacts(Arc::new(Client::new()?)))
    }
}

// ---------- čtení odpovědí ----------

/// Číslo z čísla i z textu („12,5“, „12.5 g“).
fn number(v: Option<&Value>) -> Option<f64> {
    let x = match v? {
        Value::Number(n) => n.as_f64()?,
        Value::String(s) => {
            let t: String = s.trim().replace(',', ".").chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
            t.parse().ok()?
        }
        _ => return None,
    };
    x.is_finite().then_some(x)
}

/// Text pole: řetězec, první položka seznamu, nebo podle jazyka (Search-a-licious: `{"main": …, "cs": …}`).
fn text_in(v: &Value, key: &str, lang: &str) -> String {
    fn pick<'a>(v: &'a Value, lang: &str) -> Option<&'a str> {
        match v {
            Value::String(s) => Some(s),
            Value::Array(a) => a.iter().find_map(|x| pick(x, lang)),
            Value::Object(o) => [lang, "main", "en"].iter().find_map(|k| o.get(*k).and_then(|x| pick(x, lang))).or_else(|| o.values().find_map(|x| pick(x, lang))),
            _ => None,
        }
    }
    v.get(key).and_then(|x| pick(x, lang)).map(|s| s.split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default()
}

fn text(v: &Value, key: &str) -> String {
    text_in(v, key, "")
}

/// Značka bez další a bez jazykové předpony („xx:Mlékárna“ → „Mlékárna“).
fn brand(p: &Value, lang: &str) -> String {
    let b = text_in(p, "brands", lang);
    let b = b.split(',').next().unwrap_or("").trim();
    match b.split_once(':') {
        Some((pre, rest)) if pre.len() == 2 && pre.chars().all(|c| c.is_ascii_lowercase()) => rest.trim().to_string(),
        _ => b.to_string(),
    }
}

/// Hodnoty na 100 g z `nutriments`; mimo rozsah = neznámé.
pub fn nutrients(n: &Value) -> Nutrients {
    let g = |k: &str| number(n.get(format!("{k}_100g").as_str())).filter(|x| (0.0..=100.0).contains(x));
    let kcal = number(n.get("energy-kcal_100g"))
        .or_else(|| number(n.get("energy-kj_100g")).map(|kj| kj / 4.184))
        // starší záznamy: `energy_100g` je v kJ
        .or_else(|| number(n.get("energy_100g")).map(|kj| kj / 4.184))
        .map(|k| (k * 10.0).round() / 10.0)
        .filter(|k| (0.0..=950.0).contains(k));
    let (carbs, fat) = (g("carbohydrates"), g("fat"));
    // „z toho“ nad celkem je chyba zápisu: taková hodnota se nepřevezme
    let sugar = g("sugars").filter(|s| carbs.is_none_or(|c| *s <= c + 0.1));
    let sat_fat = g("saturated-fat").filter(|s| fat.is_none_or(|f| *s <= f + 0.1));
    let salt = g("salt").or_else(|| g("sodium").map(|na| (na * 2.5 * 100.0).round() / 100.0).filter(|s| *s <= 100.0));
    Nutrients { kcal, protein: g("proteins"), carbs, sugar, fat, sat_fat, fiber: g("fiber"), salt }
}

/// Hmotnost v gramech: číslo (`product_quantity`) nebo text („500 g“, „0,5 kg“, „330 ml“ ≈ g).
pub fn grams(num: Option<&Value>, unit: Option<&str>, txt: &str) -> Option<f64> {
    let from_text = || {
        let t = txt.to_lowercase().replace(',', ".");
        let n: String = t.trim().chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
        let v: f64 = n.parse().ok()?;
        let rest = t.trim()[n.len()..].trim();
        let k = if rest.starts_with("kg") || rest.starts_with("l") && !rest.starts_with("lb") { 1000.0 } else if rest.starts_with('g') || rest.starts_with("ml") { 1.0 } else if rest.starts_with("cl") { 10.0 } else { return None };
        Some(v * k)
    };
    let v = match (number(num), unit.map(str::to_lowercase).as_deref()) {
        (Some(x), None | Some("g") | Some("ml") | Some("")) => Some(x),
        (Some(x), Some("kg") | Some("l")) => Some(x * 1000.0),
        _ => from_text(),
    };
    v.filter(|g| *g > 0.0 && *g <= 100_000.0).map(|g| (g * 10.0).round() / 10.0)
}

/// Výrobek OFF → potravina (bez id, uloží ji jádro). Bez názvu nebo energie se vynechá.
pub fn product(p: &Value, lang: &str) -> Option<Food> {
    let code = match p.get("code") {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    };
    let name = [format!("product_name_{lang}"), "product_name".into(), "product_name_en".into(), "generic_name".into()]
        .iter()
        .map(|k| text_in(p, k, lang))
        .find(|s| !s.is_empty())?;
    let per100 = nutrients(p.get("nutriments").unwrap_or(&Value::Null));
    per100.kcal?;
    let brand = brand(p, lang);
    let package_g = grams(p.get("product_quantity"), p.get("product_quantity_unit").and_then(Value::as_str), &text(p, "quantity"));
    let serving = grams(p.get("serving_quantity"), None, &text(p, "serving_size"));
    let portions = serving
        .filter(|g| *g >= 1.0 && package_g.is_none_or(|p| (g - p).abs() > 0.5))
        .map(|g| Portion { name: peaka_core::tr!("porce").to_string(), g })
        .into_iter()
        .chain(package_g.filter(|g| *g <= 2000.0).map(|g| Portion { name: peaka_core::tr!("balení").to_string(), g }))
        .collect();
    let barcode = food::clean_barcode(&code).unwrap_or_default();
    let f = Food { source: ID.into(), external_id: code, kind: "food".into(), name: name.chars().take(200).collect(), brand, barcode, per100, package_g, portions, ..Default::default() };
    // stejné kontroly jako při uložení
    food::validate(f).ok()
}

pub fn search_results(v: &Value, lang: &str) -> Vec<Food> {
    let mut seen = std::collections::HashSet::new();
    v.get("products")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|p| product(p, lang)).filter(|f| f.external_id.is_empty() || seen.insert(f.external_id.clone())).collect())
        .unwrap_or_default()
}

/// Výsledek Search-a-licious: hotová potravina, nebo jen kód výrobku, u kterého chybí hodnoty.
#[derive(Debug, PartialEq)]
pub enum Hit {
    Food(Box<Food>),
    Code(String),
}

/// Odpověď Search-a-licious (`{"hits": […]}`) → výsledky v pořadí relevance, bez zdvojení.
pub fn search_hits(v: &Value, lang: &str) -> Vec<Hit> {
    let mut seen = std::collections::HashSet::new();
    let Some(a) = v.get("hits").or_else(|| v.get("products")).and_then(Value::as_array) else { return vec![] };
    a.iter()
        .filter_map(|p| {
            let code = match p.get("code") {
                Some(Value::String(s)) => s.trim().to_string(),
                Some(Value::Number(n)) => n.to_string(),
                _ => String::new(),
            };
            if !code.is_empty() && !seen.insert(code.clone()) {
                return None;
            }
            match product(p, lang) {
                Some(f) => Some(Hit::Food(Box::new(f))),
                None => food::clean_barcode(&code).ok().filter(|c| !c.is_empty()).map(Hit::Code),
            }
        })
        .collect()
}

/// Je adresa veřejná instance OFF (world., cz., …)? Jen tam má smysl jejich Search-a-licious.
fn public_off(url: &str) -> bool {
    let host = url.split("://").nth(1).unwrap_or(url).split(['/', ':']).next().unwrap_or("");
    host == "openfoodfacts.org" || host.ends_with(".openfoodfacts.org")
}

// ---------- dotazy ----------

/// Kde a jak hledat: adresa OFF, jazyk, služby Search-a-licious.
#[derive(Clone, Debug)]
pub struct Target {
    pub url: String,
    pub lang: String,
    pub search: Vec<String>,
}

impl Target {
    pub fn new(url: &str, lang: &str, search_url: Option<&str>) -> Self {
        let url = url.trim_end_matches('/').to_string();
        let search = match search_url.map(str::trim).filter(|s| !s.is_empty()) {
            Some(s) => vec![s.trim_end_matches('/').to_string()],
            None if public_off(&url) => SEARCH_SERVICES.iter().map(|s| s.to_string()).collect(),
            None => vec![],
        };
        Target { url, lang: lang.to_string(), search }
    }
}

fn base(rt: &Runtime) -> Target {
    let cfg = rt.config(ID);
    Target::new(cfg.get("url").unwrap_or(DEFAULT_URL), cfg.get("lang").unwrap_or("cs"), cfg.get("search_url"))
}

async fn fetch(http: &reqwest::Client, url: &str, query: &[(&str, &str)]) -> Result<Option<Value>> {
    fetch_within(http, url, query, None).await
}

async fn fetch_within(http: &reqwest::Client, url: &str, query: &[(&str, &str)], timeout: Option<Duration>) -> Result<Option<Value>> {
    let mut req = http.get(url).query(query);
    if let Some(t) = timeout {
        req = req.timeout(t);
    }
    let r = req.send().await.map_err(|e| if e.is_timeout() { anyhow::anyhow!(peaka_core::tr!("Open Food Facts neodpověděl včas")) } else { e.into() })?;
    match r.status().as_u16() {
        200 => Ok(Some(r.json().await?)),
        404 => Ok(None),
        429 => bail!(peaka_core::tr!("Open Food Facts teď omezuje počet dotazů, zkus to za chvíli")),
        s => bail!(peaka_core::trf!("Open Food Facts odpověděl {s}")),
    }
}

async fn product_by_code(http: &reqwest::Client, url: &str, lang: &str, code: &str) -> Result<Option<Food>> {
    let Some(v) = fetch_within(http, &format!("{url}/api/v2/product/{code}"), &[("fields", FIELDS), ("lc", lang)], Some(SEARCH_TIMEOUT)).await? else { return Ok(None) };
    if v.get("status").and_then(Value::as_i64) == Some(0) {
        return Ok(None);
    }
    Ok(v.get("product").and_then(|p| product(p, lang)).map(|mut f| {
        if f.barcode.is_empty() {
            f.barcode = code.to_string();
        }
        f
    }))
}

impl Client {
    pub async fn search(&self, t: &Target, q: &str) -> Result<Vec<Food>> {
        let q = q.trim();
        if q.chars().count() < 3 {
            return Ok(vec![]);
        }
        let key = format!("{}|{}|{}|{}", t.url, t.search.join(","), t.lang, q.to_lowercase());
        if let Some((at, hits)) = self.cache.lock().expect("cache").get(&key) {
            if at.elapsed() < CACHE_TTL {
                return Ok(hits.clone());
            }
        }
        let hits = self.search_online(t, q).await?;
        let mut c = self.cache.lock().expect("cache");
        if c.len() >= CACHE_MAX {
            c.retain(|_, (at, _)| at.elapsed() < CACHE_TTL);
            if c.len() >= CACHE_MAX {
                c.clear();
            }
        }
        c.insert(key, (Instant::now(), hits.clone()));
        Ok(hits)
    }

    /// Search-a-licious (první služba, která odpoví), jinak staré `/cgi/search.pl`; při selhání všech první chyba.
    async fn search_online(&self, t: &Target, q: &str) -> Result<Vec<Food>> {
        let size = PAGE_SIZE.to_string();
        let langs = if t.lang == "en" { "en".to_string() } else { format!("{},en", t.lang) };
        let mut first_err = None;
        for s in &t.search {
            match fetch_within(&self.http, &format!("{s}/search"), &[("q", q), ("langs", &langs), ("page_size", &size), ("fields", FIELDS)], Some(SEARCH_TIMEOUT)).await {
                Ok(v) => return Ok(self.fill(t, v.map(|v| search_hits(&v, &t.lang)).unwrap_or_default()).await),
                Err(e) => {
                    first_err.get_or_insert(e);
                }
            }
        }
        let legacy = fetch_within(&self.http, &format!("{}/cgi/search.pl", t.url), &[("search_terms", q), ("search_simple", "1"), ("action", "process"), ("json", "1"), ("page_size", &size), ("lc", &t.lang), ("fields", FIELDS)], Some(SEARCH_TIMEOUT)).await;
        match (legacy, first_err) {
            (Ok(v), _) => Ok(v.map(|v| search_results(&v, &t.lang)).unwrap_or_default()),
            (Err(_), Some(e)) | (Err(e), None) => Err(e),
        }
    }

    /// Výsledky bez hodnot se doplní z detailu výrobku (souběžně, nejvýš FILL_MAX); co se nenačte, vypadne.
    async fn fill(&self, t: &Target, hits: Vec<Hit>) -> Vec<Food> {
        let mut set = tokio::task::JoinSet::new();
        let mut out: Vec<Option<Food>> = Vec::with_capacity(hits.len());
        let mut asked = 0;
        for (i, h) in hits.into_iter().enumerate() {
            match h {
                Hit::Food(f) => out.push(Some(*f)),
                Hit::Code(code) => {
                    out.push(None);
                    if asked < FILL_MAX {
                        asked += 1;
                        let (http, url, lang) = (self.http.clone(), t.url.clone(), t.lang.clone());
                        set.spawn(async move { (i, product_by_code(&http, &url, &lang, &code).await.ok().flatten()) });
                    }
                }
            }
        }
        while let Some(r) = set.join_next().await {
            if let Ok((i, f)) = r {
                out[i] = f;
            }
        }
        out.into_iter().flatten().collect()
    }

    pub async fn barcode(&self, t: &Target, code: &str) -> Result<Option<Food>> {
        let code = food::clean_barcode(code)?;
        if code.is_empty() {
            return Ok(None);
        }
        let Some(v) = fetch(&self.http, &format!("{}/api/v2/product/{code}", t.url), &[("fields", FIELDS), ("lc", &t.lang)]).await? else { return Ok(None) };
        if v.get("status").and_then(Value::as_i64) == Some(0) {
            return Ok(None);
        }
        Ok(v.get("product").and_then(|p| product(p, &t.lang)).map(|mut f| {
            if f.barcode.is_empty() {
                f.barcode = code.clone();
            }
            f
        }))
    }
}

impl Module for OpenFoodFacts {
    fn manifest(&self) -> &'static Manifest {
        &MANIFEST
    }

    fn check(&self, cfg: &ModuleConfig) -> Result<()> {
        let url = cfg.get("url").unwrap_or(DEFAULT_URL);
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            bail!(peaka_core::tr!("adresa Open Food Facts musí začínat https:// nebo http://"));
        }
        let lang = cfg.get("lang").unwrap_or("cs");
        if lang.len() != 2 || !lang.chars().all(|c| c.is_ascii_lowercase()) {
            bail!(peaka_core::tr!("jazyk jako dvě malá písmena (cs, en…)"));
        }
        if let Some(s) = cfg.get("search_url").map(str::trim).filter(|s| !s.is_empty()) {
            if !(s.starts_with("https://") || s.starts_with("http://")) {
                bail!(peaka_core::tr!("adresa hledání musí začínat https:// nebo http://"));
            }
        }
        Ok(())
    }

    fn food_search(&self, rt: Arc<Runtime>, query: String) -> BoxFuture<Result<Vec<Food>>> {
        let (t, c) = (base(&rt), self.0.clone());
        Box::pin(async move { c.search(&t, &query).await })
    }

    fn food_barcode(&self, rt: Arc<Runtime>, code: String) -> BoxFuture<Result<Option<Food>>> {
        let (t, c) = (base(&rt), self.0.clone());
        Box::pin(async move { c.barcode(&t, &code).await })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // syntetické výrobky ve tvaru odpovědi OFF
    fn yogurt() -> Value {
        json!({
            "code": "4000000000013",
            "product_name": "Yogurt natural",
            "product_name_cs": "Jogurt bílý",
            "brands": "Ukázková mlékárna, Jiná",
            "quantity": "150 g",
            "product_quantity": "150",
            "serving_size": "75 g",
            "serving_quantity": 75,
            "nutriments": { "energy-kcal_100g": 66, "proteins_100g": "4,5", "carbohydrates_100g": 5.2, "sugars_100g": 5.2, "fat_100g": 3, "saturated-fat_100g": 2, "salt_100g": 0.1 }
        })
    }

    #[test]
    fn vyrobek_z_off() {
        let f = product(&yogurt(), "cs").unwrap();
        assert_eq!((f.name.as_str(), f.brand.as_str(), f.barcode.as_str(), f.source.as_str()), ("Jogurt bílý", "Ukázková mlékárna", "4000000000013", ID));
        assert_eq!((f.per100.kcal, f.per100.protein, f.per100.fiber), (Some(66.0), Some(4.5), None));
        assert_eq!(f.package_g, Some(150.0));
        assert_eq!(f.portions.iter().map(|p| (p.name.as_str(), p.g)).collect::<Vec<_>>(), [("porce", 75.0), ("balení", 150.0)]);
        // v angličtině jiný název
        assert_eq!(product(&yogurt(), "en").unwrap().name, "Yogurt natural");
    }

    #[test]
    fn defenzivni_cteni() {
        // kJ místo kcal, sodík místo soli, množství jen textem
        let p = json!({ "code": 4000000000020u64, "product_name": "  Chléb   kváskový ", "quantity": "0,5 kg", "nutriments": { "energy-kj_100g": 1046, "sodium_100g": 0.4, "carbohydrates_100g": 48, "proteins_100g": 8, "fat_100g": 1 } });
        let f = product(&p, "cs").unwrap();
        assert_eq!((f.name.as_str(), f.per100.kcal, f.per100.salt, f.package_g), ("Chléb kváskový", Some(250.0), Some(1.0), Some(500.0)));
        // bez názvu, bez energie, nesmyslné hodnoty
        assert!(product(&json!({ "code": "1", "nutriments": { "energy-kcal_100g": 50 } }), "cs").is_none());
        assert!(product(&json!({ "product_name": "Voda" }), "cs").is_none());
        let bad = product(&json!({ "product_name": "Chyba", "nutriments": { "energy-kcal_100g": 50, "carbohydrates_100g": 5, "sugars_100g": 40 } }), "cs").unwrap();
        assert_eq!((bad.per100.carbs, bad.per100.sugar), (Some(5.0), None), "cukry nad sacharidy se nepřevezmou");
        let odd = product(&json!({ "product_name": "Sirup", "nutriments": { "energy-kcal_100g": "300", "fat_100g": 250, "proteins_100g": null } }), "cs").unwrap();
        assert_eq!((odd.per100.kcal, odd.per100.fat, odd.per100.protein), (Some(300.0), None, None));
        // výsledky hledání bez zdvojení
        let v = json!({ "products": [yogurt(), yogurt(), { "product_name": "Bez energie" }] });
        assert_eq!(search_results(&v, "cs").len(), 1);
        assert!(search_results(&json!({ "error": "x" }), "cs").is_empty());
    }

    #[test]
    fn hmotnost() {
        assert_eq!(grams(Some(&json!(330)), Some("ml"), ""), Some(330.0));
        assert_eq!(grams(None, None, "1,5 l"), Some(1500.0));
        assert_eq!(grams(None, None, "25 cl"), Some(250.0));
        assert_eq!(grams(None, None, "6 x 125 g"), None);
        assert_eq!(grams(Some(&json!("abc")), None, "2 ks"), None);
    }

    #[test]
    fn vysledky_search_a_licious() {
        // tvar Search-a-licious: název podle jazyků, značky jako seznam s předponou, u části chybí hodnoty
        let v = json!({ "hits": [
            { "code": "4000000000020", "product_name": { "main": "Oat flakes", "cs": "Ovesné vločky" }, "brands": ["xx:Ukázka", "Jiná"],
              "nutriments": { "energy-kcal_100g": 372, "proteins_100g": 13 } },
            { "code": "4000000000020", "product_name": "Zdvojený" },
            { "code": "4000000000037", "product_name": "Tvaroh" },
            { "code": "bez-kodu", "product_name": "Nic" },
        ], "count": 3, "page": 1, "page_size": 20 });
        let h = search_hits(&v, "cs");
        assert_eq!(h.len(), 2);
        let Hit::Food(f) = &h[0] else { panic!("{h:?}") };
        assert_eq!((f.name.as_str(), f.brand.as_str()), ("Ovesné vločky", "Ukázka"));
        assert_eq!(h[1], Hit::Code("4000000000037".into()));
        // „Marke: X“ není jazyková předpona
        assert_eq!(brand(&json!({ "brands": "Pekárna: Speciál, Druhá" }), "cs"), "Pekárna: Speciál");
        // kde hledat
        assert_eq!(Target::new("https://cz.openfoodfacts.org/", "cs", None).search.len(), 2);
        assert!(Target::new("http://127.0.0.1:8001", "cs", None).search.is_empty());
        assert_eq!(Target::new("http://127.0.0.1:8001", "cs", Some("http://127.0.0.1:9/")).search, ["http://127.0.0.1:9"]);
        assert!(!public_off("https://openfoodfacts.org.example.com"));
    }

    #[tokio::test]
    async fn search_a_licious_se_zalohou() {
        use axum::{extract::{Path, Query}, routing::get, Json, Router};
        use std::collections::HashMap as M;
        // služba 1 nedostupná (503), služba 2 vrací hity (jeden bez hodnot, doplní se z detailu výrobku)
        let app = Router::new()
            .route("/down/search", get(|| async { axum::http::StatusCode::SERVICE_UNAVAILABLE }))
            .route("/up/search", get(|Query(q): Query<M<String, String>>| async move {
                assert_eq!((q["q"].as_str(), q["langs"].as_str()), ("jogurt", "cs,en"));
                Json(json!({ "hits": [{ "code": "4000000000013", "product_name": "Jogurt" }, { "code": "4000000000099", "product_name": "Neznámý" }] }))
            }))
            .route("/api/v2/product/{code}", get(|Path(code): Path<String>| async move {
                if code == "4000000000013" { Ok(Json(json!({ "status": 1, "product": yogurt() }))) } else { Err(axum::http::StatusCode::NOT_FOUND) }
            }))
            .route("/cgi/search.pl", get(|| async { axum::http::StatusCode::SERVICE_UNAVAILABLE }));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let off = Client::new().unwrap();
        let t = Target { url: url.clone(), lang: "cs".into(), search: vec![format!("{url}/down"), format!("{url}/up")] };
        let r = off.search(&t, "jogurt").await.unwrap();
        assert_eq!(r.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["Jogurt bílý"]);
        // všechno dole: srozumitelná chyba z první služby
        let t = Target { url: url.clone(), lang: "cs".into(), search: vec![format!("{url}/down")] };
        assert!(off.search(&t, "tvaroh").await.unwrap_err().to_string().contains("503"));
    }

    #[tokio::test]
    async fn dotazy_na_server() {
        use axum::{extract::Path, routing::get, Json, Router};
        let app = Router::new()
            .route("/api/v2/product/{code}", get(|Path(code): Path<String>| async move {
                if code == "4000000000013" { Ok(Json(json!({ "status": 1, "product": yogurt() }))) } else { Err(axum::http::StatusCode::NOT_FOUND) }
            }))
            .route("/cgi/search.pl", get(|| async { Json(json!({ "count": 1, "products": [yogurt()] })) }));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let off = Client::new().unwrap();
        // vlastní instance (ne *.openfoodfacts.org): hledá se starým /cgi/search.pl
        let t = Target::new(&url, "cs", None);
        assert_eq!(off.barcode(&t, "4000000000013").await.unwrap().unwrap().name, "Jogurt bílý");
        assert!(off.barcode(&t, "4000000000020").await.unwrap().is_none());
        assert!(off.barcode(&t, "12").await.is_err());
        assert_eq!(off.search(&t, "jogurt").await.unwrap().len(), 1);
        assert!(off.search(&t, "jo").await.unwrap().is_empty(), "krátký dotaz");
        assert_eq!(off.cache.lock().unwrap().len(), 1);
    }
}
