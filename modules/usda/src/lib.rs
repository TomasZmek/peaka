//! Modul `usda`: databáze potravin USDA FoodData Central (#348).
//!
//! Otevřená databáze ministerstva zemědělství USA (volné dílo, CC0). Peaka hledá jen to, co uživatel zadá
//! (`POST /v1/foods/search`), a to v datech Foundation, SR Legacy a Survey (FNDDS): suroviny a běžná jídla,
//! ne americké značkové výrobky. Názvy jsou anglicky. Klíč z api.data.gov je zdarma; jde jen přes env
//! (`USDA_API_KEY`) a posílá se v hlavičce `X-Api-Key`, ne v adrese. Limit je 1 000 dotazů za hodinu, odpovědi
//! se proto drží hodinu v paměti. Použitou potravinu uloží jádro do vlastní databáze (#344).
//!
//! Převod hodnot: sacharidy jako na evropském štítku (využitelné). USDA udává „by difference“ včetně
//! vlákniny, proto se vláknina odečte; součet cukrů a škrobu („by summation“) se vezme, jak je. Energie v kcal,
//! jinak podle Atwatera, jinak z kJ; sůl ze sodíku (mg × 2,5). Odpovědi se čtou defenzivně (ploché hodnoty
//! z hledání i vnořené z detailu), chybějící = neznámé.
use anyhow::{bail, Result};
use peaka_core::{
    food::{self, Food, Nutrients, Portion},
    jobs::BoxFuture,
    module::{Capability, ConfigField, Manifest, Module, ModuleConfig},
    runtime::Runtime,
};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

pub const ID: &str = "usda";
pub const DEFAULT_URL: &str = "https://api.nal.usda.gov/fdc";
pub const DEFAULT_TYPES: &str = "Foundation,SR Legacy,Survey (FNDDS)";
const TYPES: &[&str] = &[
    "Foundation",
    "SR Legacy",
    "Survey (FNDDS)",
    "Branded",
    "Experimental",
];
const USER_AGENT: &str = concat!(
    "Peaka/",
    env!("CARGO_PKG_VERSION"),
    " (self-hosted; +https://github.com/tomaszmek/peaka)"
);
const CACHE_TTL: Duration = Duration::from_secs(3600);
const CACHE_MAX: usize = 300;
const PAGE_SIZE: usize = 20;
/// Kolik měr (šálek, kus…) se převezme jako porce.
const PORTIONS_MAX: usize = 3;

static MANIFEST: Manifest = Manifest {
    id: ID,
    name: peaka_core::tr!("USDA FoodData Central"),
    description: peaka_core::tr!("Databáze surovin a běžných jídel ministerstva zemědělství USA pro Jídelníček, názvy anglicky (hledej např. oats, chicken breast). Potřebuje bezplatný klíč z api.data.gov."),
    version: 1,
    capabilities: &[Capability::FoodSource],
    config: &[
        ConfigField {
            key: "api_key",
            label: peaka_core::tr!("API klíč data.gov (zdarma na fdc.nal.usda.gov/api-key-signup)"),
            env: "USDA_API_KEY",
            secret: true,
            required: true,
            default: None,
        },
        ConfigField {
            key: "data_types",
            label: peaka_core::tr!("Druhy dat oddělené čárkou (Foundation, SR Legacy, Survey (FNDDS), Branded)"),
            env: "USDA_DATA_TYPES",
            secret: false,
            required: true,
            default: Some(DEFAULT_TYPES),
        },
        ConfigField {
            key: "url",
            label: peaka_core::tr!("Adresa API FoodData Central"),
            env: "USDA_URL",
            secret: false,
            required: true,
            default: Some(DEFAULT_URL),
        },
    ],
    permissions: &[],
    nav: &[],
    default_enabled: false,
};

pub struct Usda(Arc<Client>);

impl Usda {
    pub fn new() -> Result<Self> {
        Ok(Usda(Arc::new(Client::new()?)))
    }
}

/// Klient FoodData Central s mezipamětí hledání.
pub struct Client {
    http: reqwest::Client,
    cache: Mutex<HashMap<String, (Instant, Vec<Food>)>>,
}

impl Client {
    pub fn new() -> Result<Self> {
        Ok(Client {
            http: reqwest::Client::builder()
                .user_agent(USER_AGENT)
                .timeout(Duration::from_secs(6))
                .build()?,
            cache: Mutex::default(),
        })
    }
}

// ---------- čtení odpovědí ----------

fn number(v: Option<&Value>) -> Option<f64> {
    let x = match v? {
        Value::Number(n) => n.as_f64()?,
        Value::String(s) => s.trim().replace(',', ".").parse().ok()?,
        _ => return None,
    };
    x.is_finite().then_some(x)
}

/// Jedna živina: id, číslo (starší kód, např. „208“), jednotka a hodnota na 100 g.
/// Hledání vrací ploché `{nutrientId, nutrientNumber, unitName, value}`, detail vnořené `{nutrient: {…}, amount}`.
struct Nutrient {
    id: i64,
    number: String,
    unit: String,
    value: f64,
}

fn nutrient_list(f: &Value) -> Vec<Nutrient> {
    let Some(a) = f.get("foodNutrients").and_then(Value::as_array) else {
        return vec![];
    };
    a.iter()
        .filter_map(|n| {
            let inner = n.get("nutrient").unwrap_or(n);
            let id = inner
                .get("id")
                .or_else(|| n.get("nutrientId"))
                .and_then(Value::as_i64)
                .unwrap_or(0);
            let number = match inner.get("number").or_else(|| n.get("nutrientNumber")) {
                Some(Value::String(s)) => s.trim().to_string(),
                Some(Value::Number(x)) => x.to_string(),
                _ => String::new(),
            };
            let unit = inner
                .get("unitName")
                .or_else(|| n.get("unitName"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_lowercase();
            let value = number_or(n.get("value"), n.get("amount"))?;
            Some(Nutrient {
                id,
                number,
                unit,
                value,
            })
        })
        .collect()
}

fn number_or(a: Option<&Value>, b: Option<&Value>) -> Option<f64> {
    number(a).or_else(|| number(b))
}

/// Hodnoty na 100 g z živin FoodData Central; mimo rozsah = neznámé.
pub fn nutrients(f: &Value) -> Nutrients {
    let list = nutrient_list(f);
    // hodnota podle id nebo čísla živiny, převedená na gramy
    let find = |ids: &[i64], numbers: &[&str]| {
        list.iter().find(|n| {
            ids.contains(&n.id) || (!n.number.is_empty() && numbers.contains(&n.number.as_str()))
        })
    };
    let grams = |ids: &[i64], numbers: &[&str]| {
        find(ids, numbers)
            .map(|n| match n.unit.as_str() {
                "mg" => n.value / 1000.0,
                "µg" | "ug" => n.value / 1_000_000.0,
                _ => n.value,
            })
            .filter(|x| (0.0..=100.0).contains(x))
    };
    let round = |x: f64| (x * 10.0).round() / 10.0;
    let kcal = [
        (&[1008_i64][..], &["208"][..]),
        (&[2047], &["957"]),
        (&[2048], &["958"]),
    ]
    .iter()
    .find_map(|(i, n)| find(i, n).filter(|x| x.unit != "kj").map(|x| x.value))
    .or_else(|| find(&[1062], &["268"]).map(|x| x.value / 4.184))
    .map(round)
    .filter(|k| (0.0..=950.0).contains(k));
    let fiber = grams(&[1079], &["291"]);
    // využitelné sacharidy jako na evropském štítku
    let carbs = grams(&[1050], &["205.2"])
        .or_else(|| grams(&[1005], &["205"]).map(|c| round((c - fiber.unwrap_or(0.0)).max(0.0))));
    let fat = grams(&[1004], &["204"]);
    let sugar =
        grams(&[2000, 1063], &["269", "269.3"]).filter(|s| carbs.is_none_or(|c| *s <= c + 0.1));
    let sat_fat = grams(&[1258], &["606"]).filter(|s| fat.is_none_or(|f| *s <= f + 0.1));
    let salt = grams(&[1093], &["307"])
        .map(|na| (na * 2.5 * 100.0).round() / 100.0)
        .filter(|s| *s <= 100.0);
    Nutrients {
        kcal,
        protein: grams(&[1003], &["203"]),
        carbs,
        sugar,
        fat,
        sat_fat,
        fiber,
        salt,
    }
}

/// Míry z `foodMeasures` (hledání) nebo `foodPortions` (detail) jako porce: „1 cup“ = 85 g.
fn portions(f: &Value) -> Vec<Portion> {
    let mut out: Vec<Portion> = vec![];
    let list = f
        .get("foodMeasures")
        .or_else(|| f.get("foodPortions"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for m in &list {
        let Some(g) = number(m.get("gramWeight")).filter(|g| (1.0..=2000.0).contains(g)) else {
            continue;
        };
        // FNDDS u nápojů: „Guideline amount per fl oz of beverage“ je pomocná hodnota, ne porce
        if m.get("disseminationText")
            .and_then(Value::as_str)
            .is_some_and(|t| t.to_lowercase().starts_with("guideline amount"))
        {
            continue;
        }
        let name = ["disseminationText", "portionDescription", "modifier"]
            .iter()
            .filter_map(|k| m.get(*k).and_then(Value::as_str))
            .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
            .find(|s| !s.is_empty())
            .unwrap_or_default();
        let name = if name.is_empty() || name.eq_ignore_ascii_case("quantity not specified") {
            peaka_core::tr!("porce").to_string()
        } else {
            name.chars().take(60).collect()
        };
        let g = (g * 10.0).round() / 10.0;
        if !out.iter().any(|p| p.name == name || (p.g - g).abs() < 0.5) {
            out.push(Portion { name, g });
        }
        if out.len() >= PORTIONS_MAX {
            break;
        }
    }
    // značkové výrobky: velikost porce v gramech
    if out.is_empty() {
        let unit = f
            .get("servingSizeUnit")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_lowercase();
        if let Some(g) = number(f.get("servingSize")).filter(|g| {
            (1.0..=2000.0).contains(g) && (unit == "g" || unit == "grm" || unit == "ml")
        }) {
            out.push(Portion {
                name: peaka_core::tr!("porce").to_string(),
                g: (g * 10.0).round() / 10.0,
            });
        }
    }
    out
}

/// Potravina FoodData Central → potravina Peaky (bez id, uloží ji jádro). Bez názvu nebo energie se vynechá.
pub fn food_of(f: &Value) -> Option<Food> {
    let id = match f.get("fdcId") {
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::String(s)) => s.trim().to_string(),
        _ => return None,
    };
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let name = f
        .get("description")
        .and_then(Value::as_str)
        .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|s| !s.is_empty())?;
    let per100 = nutrients(f);
    per100.kcal?;
    let brand = ["brandName", "brandOwner"]
        .iter()
        .filter_map(|k| f.get(*k).and_then(Value::as_str))
        .map(str::trim)
        .find(|s| !s.is_empty())
        .unwrap_or("")
        .chars()
        .take(100)
        .collect();
    let barcode = f
        .get("gtinUpc")
        .and_then(Value::as_str)
        .and_then(|c| food::clean_barcode(c).ok())
        .unwrap_or_default();
    let x = Food {
        source: ID.into(),
        external_id: id,
        kind: "food".into(),
        name: name.chars().take(200).collect(),
        brand,
        barcode,
        per100,
        portions: portions(f),
        ..Default::default()
    };
    food::validate(x).ok()
}

/// Odpověď hledání (`{"foods": […]}`) → potraviny v pořadí relevance, bez zdvojení.
pub fn search_results(v: &Value) -> Vec<Food> {
    let mut seen = std::collections::HashSet::new();
    v.get("foods")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(food_of)
                .filter(|f| seen.insert(f.external_id.clone()))
                .collect()
        })
        .unwrap_or_default()
}

/// Druhy dat z nastavení; neznámé se zahodí, prázdné = výchozí.
pub fn data_types(s: &str) -> Vec<&'static str> {
    let out: Vec<&'static str> = s
        .split(',')
        .filter_map(|t| {
            TYPES
                .iter()
                .find(|x| x.eq_ignore_ascii_case(t.trim()))
                .copied()
        })
        .collect();
    if out.is_empty() {
        data_types(DEFAULT_TYPES)
    } else {
        out
    }
}

// ---------- dotazy ----------

/// Kde a jak hledat.
#[derive(Clone)]
pub struct Target {
    pub url: String,
    pub key: String,
    pub types: Vec<&'static str>,
}

fn target(rt: &Runtime) -> Target {
    let cfg = rt.config(ID);
    Target {
        url: cfg
            .get("url")
            .unwrap_or(DEFAULT_URL)
            .trim_end_matches('/')
            .to_string(),
        key: cfg.get("api_key").unwrap_or("").to_string(),
        types: data_types(cfg.get("data_types").unwrap_or(DEFAULT_TYPES)),
    }
}

impl Client {
    pub async fn search(&self, t: &Target, q: &str) -> Result<Vec<Food>> {
        let q = q.split_whitespace().collect::<Vec<_>>().join(" ");
        if q.chars().count() < 3 {
            return Ok(vec![]);
        }
        let key = format!("{}|{}|{}", t.url, t.types.join(","), q.to_lowercase());
        if let Some((at, hits)) = self.cache.lock().expect("cache").get(&key) {
            if at.elapsed() < CACHE_TTL {
                return Ok(hits.clone());
            }
        }
        let body =
            json!({ "query": q, "dataType": t.types, "pageSize": PAGE_SIZE, "pageNumber": 1 });
        let r = self
            .http
            .post(format!("{}/v1/foods/search", t.url))
            .header("X-Api-Key", &t.key)
            .json(&body)
            .send()
            .await
            .map_err(|e| {
                if e.is_timeout() {
                    anyhow::anyhow!(peaka_core::tr!("USDA neodpověděla včas"))
                } else {
                    e.into()
                }
            })?;
        let hits = match r.status().as_u16() {
            200 => search_results(&r.json::<Value>().await?),
            401 | 403 => bail!(peaka_core::tr!(
                "USDA odmítla API klíč, zkontroluj ho v nastavení modulu"
            )),
            429 => bail!(peaka_core::tr!(
                "vyčerpán hodinový limit dotazů na USDA, zkus to později"
            )),
            s => bail!(peaka_core::trf!("USDA odpověděla {s}")),
        };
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
}

impl Module for Usda {
    fn manifest(&self) -> &'static Manifest {
        &MANIFEST
    }

    fn check(&self, cfg: &ModuleConfig) -> Result<()> {
        let key = cfg.get("api_key").map(str::trim).unwrap_or("");
        if key.is_empty() {
            bail!(peaka_core::tr!(
                "chybí API klíč data.gov (zdarma na fdc.nal.usda.gov/api-key-signup)"
            ));
        }
        if key.len() < 8
            || !key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            bail!(peaka_core::tr!(
                "API klíč data.gov vypadá jinak (písmena a číslice)"
            ));
        }
        let url = cfg.get("url").unwrap_or(DEFAULT_URL);
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            bail!(peaka_core::tr!(
                "adresa API musí začínat https:// nebo http://"
            ));
        }
        let types = cfg.get("data_types").unwrap_or(DEFAULT_TYPES);
        if types.split(',').any(|t| {
            !t.trim().is_empty() && !TYPES.iter().any(|x| x.eq_ignore_ascii_case(t.trim()))
        }) {
            bail!(peaka_core::tr!("neznámý druh dat; povolené: Foundation, SR Legacy, Survey (FNDDS), Branded, Experimental"));
        }
        Ok(())
    }

    fn food_search(&self, rt: Arc<Runtime>, query: String) -> BoxFuture<Result<Vec<Food>>> {
        let (t, c) = (target(&rt), self.0.clone());
        Box::pin(async move { c.search(&t, &query).await })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // syntetické potraviny ve tvaru odpovědi hledání FoodData Central (vymyšlené hodnoty)
    fn oats() -> Value {
        json!({
            "fdcId": 9000001, "description": "Oats,  rolled, dry", "dataType": "SR Legacy",
            "foodNutrients": [
                { "nutrientId": 1008, "nutrientNumber": "208", "unitName": "KCAL", "value": 380 },
                { "nutrientId": 1062, "nutrientNumber": "268", "unitName": "kJ", "value": 1590 },
                { "nutrientId": 1003, "nutrientNumber": "203", "unitName": "G", "value": 13.5 },
                { "nutrientId": 1005, "nutrientNumber": "205", "unitName": "G", "value": 68 },
                { "nutrientId": 1079, "nutrientNumber": "291", "unitName": "G", "value": 10 },
                { "nutrientId": 2000, "nutrientNumber": "269", "unitName": "G", "value": 1 },
                { "nutrientId": 1004, "nutrientNumber": "204", "unitName": "G", "value": 6.5 },
                { "nutrientId": 1258, "nutrientNumber": "606", "unitName": "G", "value": 1.2 },
                { "nutrientId": 1093, "nutrientNumber": "307", "unitName": "MG", "value": 6 }
            ],
            "foodMeasures": [
                { "disseminationText": "1 cup", "gramWeight": 80 },
                { "disseminationText": "1  tbsp", "gramWeight": 5 },
                { "disseminationText": "1 cup", "gramWeight": 81 },
                { "disseminationText": "Guideline amount per fl oz of beverage", "gramWeight": 2.5 },
                { "disseminationText": "Guideline amount per cup of beverage", "gramWeight": 20 },
                { "disseminationText": "Quantity not specified", "gramWeight": 40 },
                { "disseminationText": "1 bag", "gramWeight": 5000 }
            ]
        })
    }

    #[test]
    fn potravina_z_usda() {
        let f = food_of(&oats()).unwrap();
        assert_eq!(
            (
                f.name.as_str(),
                f.external_id.as_str(),
                f.source.as_str(),
                f.brand.as_str()
            ),
            ("Oats, rolled, dry", "9000001", ID, "")
        );
        let n = &f.per100;
        assert_eq!(
            (n.kcal, n.protein, n.fiber, n.fat, n.sat_fat),
            (Some(380.0), Some(13.5), Some(10.0), Some(6.5), Some(1.2))
        );
        assert_eq!(n.carbs, Some(58.0), "sacharidy bez vlákniny jako na štítku");
        assert_eq!((n.sugar, n.salt), (Some(1.0), Some(0.02)));
        assert_eq!(
            f.portions
                .iter()
                .map(|p| (p.name.as_str(), p.g))
                .collect::<Vec<_>>(),
            [("1 cup", 80.0), ("1 tbsp", 5.0), ("porce", 40.0)]
        );
    }

    #[test]
    fn defenzivni_cteni() {
        // detail (vnořené živiny), energie jen podle Atwatera, sacharidy součtem, značkový výrobek s porcí
        let p = json!({ "fdcId": "9000002", "description": "Bread, sourdough", "brandOwner": " Ukázková pekárna ", "gtinUpc": "4000000000013",
            "servingSize": 50, "servingSizeUnit": "g",
            "foodNutrients": [
                { "nutrient": { "id": 2047, "number": "957", "unitName": "kcal" }, "amount": 250 },
                { "nutrient": { "id": 1050, "number": "205.2", "unitName": "g" }, "amount": 48 },
                { "nutrient": { "id": 1079, "number": "291", "unitName": "g" }, "amount": 3 },
                { "nutrient": { "id": 1093, "number": "307", "unitName": "mg" }, "amount": 400 },
                { "nutrient": { "id": 1003, "number": "203", "unitName": "g" } }
            ] });
        let f = food_of(&p).unwrap();
        assert_eq!(
            (
                f.per100.kcal,
                f.per100.carbs,
                f.per100.salt,
                f.per100.protein
            ),
            (Some(250.0), Some(48.0), Some(1.0), None)
        );
        assert_eq!(
            (f.brand.as_str(), f.barcode.as_str()),
            ("Ukázková pekárna", "4000000000013")
        );
        assert_eq!(
            f.portions
                .iter()
                .map(|p| (p.name.as_str(), p.g))
                .collect::<Vec<_>>(),
            [("porce", 50.0)]
        );
        // jen kJ
        let kj = json!({ "fdcId": 3, "description": "X", "foodNutrients": [{ "nutrientNumber": "268", "unitName": "kJ", "value": 418.4 }] });
        assert_eq!(food_of(&kj).unwrap().per100.kcal, Some(100.0));
        // bez id, bez názvu, bez energie, nesmysly
        assert!(food_of(&json!({ "description": "Bez id", "foodNutrients": [{ "nutrientId": 1008, "unitName": "KCAL", "value": 50 }] })).is_none());
        assert!(food_of(&json!({ "fdcId": 4, "foodNutrients": [{ "nutrientId": 1008, "unitName": "KCAL", "value": 50 }] })).is_none());
        assert!(food_of(&json!({ "fdcId": 5, "description": "Voda" })).is_none());
        let odd = food_of(&json!({ "fdcId": 6, "description": "Sirup", "foodNutrients": [
            { "nutrientId": 1008, "unitName": "KCAL", "value": "300" }, { "nutrientId": 1004, "unitName": "G", "value": 250 },
            { "nutrientId": 1005, "unitName": "G", "value": 5 }, { "nutrientId": 2000, "unitName": "G", "value": 40 }] })).unwrap();
        assert_eq!(
            (
                odd.per100.kcal,
                odd.per100.fat,
                odd.per100.carbs,
                odd.per100.sugar
            ),
            (Some(300.0), None, Some(5.0), None)
        );
        // výsledky hledání bez zdvojení
        assert_eq!(
            search_results(&json!({ "foods": [oats(), oats(), { "fdcId": 7 }] })).len(),
            1
        );
        assert!(search_results(&json!({ "error": "x" })).is_empty());
    }

    #[test]
    fn druhy_dat_a_kontrola() {
        assert_eq!(
            data_types("sr legacy, foundation ,nic"),
            ["SR Legacy", "Foundation"]
        );
        assert_eq!(
            data_types(""),
            ["Foundation", "SR Legacy", "Survey (FNDDS)"]
        );
        let m = Usda::new().unwrap();
        let cfg = |pairs: &[(&str, &str)]| {
            let stored: std::collections::BTreeMap<String, String> = pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            // tajný klíč jde z úložiště tajných hodnot, ostatní z nastavení
            ModuleConfig::resolve_with(&MANIFEST, Some(&stored), &|_| None, &|k| {
                stored.get(k).cloned()
            })
        };
        assert!(m.check(&cfg(&[])).is_err(), "bez klíče");
        assert!(m.check(&cfg(&[("api_key", "k1234567890")])).is_ok());
        assert!(m.check(&cfg(&[("api_key", "klíč s mezerou")])).is_err());
        assert!(m
            .check(&cfg(&[
                ("api_key", "k1234567890"),
                ("data_types", "Foundation, Nic")
            ]))
            .is_err());
    }

    #[tokio::test]
    async fn dotazy_na_server() {
        use axum::{http::HeaderMap, routing::post, Json, Router};
        let app = Router::new().route(
            "/v1/foods/search",
            post(|h: HeaderMap, Json(b): Json<Value>| async move {
                if h.get("x-api-key").and_then(|v| v.to_str().ok()) != Some("k1234567890") {
                    return Err(axum::http::StatusCode::FORBIDDEN);
                }
                assert_eq!(b["dataType"], json!(["Foundation", "SR Legacy"]));
                assert_eq!(b["query"], "rolled oats");
                Ok(Json(json!({ "totalHits": 1, "foods": [oats()] })))
            }),
        );
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let c = Client::new().unwrap();
        let t = Target {
            url: url.clone(),
            key: "k1234567890".into(),
            types: vec!["Foundation", "SR Legacy"],
        };
        assert_eq!(
            c.search(&t, "  rolled   oats ").await.unwrap()[0].name,
            "Oats, rolled, dry"
        );
        assert!(c.search(&t, "oa").await.unwrap().is_empty(), "krátký dotaz");
        assert_eq!(c.cache.lock().unwrap().len(), 1);
        let bad = Target {
            key: "spatny-klic".into(),
            ..t
        };
        assert!(c
            .search(&bad, "egg")
            .await
            .unwrap_err()
            .to_string()
            .contains("klíč"));
    }
}
