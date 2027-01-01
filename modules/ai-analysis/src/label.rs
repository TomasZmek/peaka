//! Štítek přes AI (#347): z fotky nutriční tabulky (a přední strany) návrh potraviny pro Jídelníček.
//!
//! Jde přes server modelu, který si uživatel nastavil v AI rozboru (OpenAI, nebo lokální model s viděním,
//! např. qwen2.5vl / gemma3 v Ollamě). Fotky se jen přepošlou modelu, Peaka je neukládá. Odpověď je
//! nedůvěryhodná: čísla se ořežou do rozsahů, porce se přepočítá na 100 g a kontroly rozporů udělá jádro
//! (`food::label_warnings`). Uloží se až to, co uživatel potvrdí.
use crate::llm::{self, CallError};
use anyhow::{bail, Result};
use peaka_core::food::{Food, LabelRead, Nutrients, Portion};
use serde_json::{json, Value};

const PROMPT: &str = "You read food packaging photos (the nutrition facts table, optionally the front of the package). \
Return exactly what is printed, do not guess or use general knowledge. \
Values: take the column per 100 g (or 100 ml); if only a per-serving column exists, return it with per = \"serving\" and the serving size in grams. \
energy_kj and energy_kcal separately as printed (null if not printed). Carbohydrates total, sugars (of which), fat total, saturates (of which), fibre, protein, salt in grams. \
If sodium is printed instead of salt, return sodium_g and salt null. \
name: product name in the language of the package (short, without marketing claims), brand: manufacturer or brand, package_g: net weight in grams (convert kg, ml ≈ g), barcode: digits of the EAN if readable, else null. \
Use null for anything you cannot read with confidence.";

pub fn schema() -> Value {
    let num = || json!({"type": ["number", "null"]});
    let s = || json!({"type": ["string", "null"]});
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["name", "brand", "barcode", "package_g", "per", "serving_g", "energy_kj", "energy_kcal", "protein", "carbs", "sugar", "fat", "sat_fat", "fiber", "salt", "sodium_g"],
        "properties": {
            "name": s(), "brand": s(), "barcode": s(), "package_g": num(),
            "per": {"type": "string", "enum": ["100g", "serving"]},
            "serving_g": num(), "energy_kj": num(), "energy_kcal": num(),
            "protein": num(), "carbs": num(), "sugar": num(), "fat": num(), "sat_fat": num(), "fiber": num(), "salt": num(), "sodium_g": num(),
        }
    })
}

/// Tělo požadavku Chat Completions s fotkami (`image_url` jako data URL).
pub fn request_body(model: &str, images: &[String], strict: bool) -> Value {
    let mut system = PROMPT.to_string();
    let response_format = if strict {
        json!({"type": "json_schema", "json_schema": {"name": "stitek", "strict": true, "schema": schema()}})
    } else {
        system.push_str("\n\nJSON schema of the answer:\n");
        system.push_str(&schema().to_string());
        json!({"type": "json_object"})
    };
    let mut content = vec![json!({"type": "text", "text": "Nutrition label photos:"})];
    content.extend(images.iter().map(|i| json!({"type": "image_url", "image_url": {"url": i, "detail": "high"}})));
    let mut b = json!({
        "model": model,
        "messages": [{"role": "system", "content": system}, {"role": "user", "content": content}],
        "response_format": response_format,
    });
    if !llm::fixed_temperature(model) {
        b["temperature"] = json!(0.0);
    }
    b
}

fn num(v: &Value, k: &str) -> Option<f64> {
    let x = match v.get(k)? {
        Value::Number(n) => n.as_f64()?,
        Value::String(s) => s.trim().replace(',', ".").parse().ok()?,
        _ => return None,
    };
    x.is_finite().then_some(x)
}

fn text(v: &Value, k: &str, max: usize) -> String {
    v.get(k).and_then(Value::as_str).map(|s| s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max).collect()).unwrap_or_default()
}

fn r1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

/// Odpověď modelu → návrh potraviny na 100 g. Nesmysly (mimo rozsah) = neznámé.
pub fn parse(v: &Value) -> Result<LabelRead> {
    let serving = num(v, "serving_g").filter(|g| (1.0..=2000.0).contains(g));
    let per_serving = v.get("per").and_then(Value::as_str) == Some("serving");
    if per_serving && serving.is_none() {
        bail!(peaka_core::tr!("na štítku jsou hodnoty jen na porci bez její hmotnosti"));
    }
    // přepočet na 100 g
    let k = if per_serving { 100.0 / serving.unwrap_or(100.0) } else { 1.0 };
    let g = |key: &str| num(v, key).map(|x| r1(x * k)).filter(|x| (0.0..=100.0).contains(x));
    let kj = num(v, "energy_kj").map(|x| r1(x * k)).filter(|x| (0.0..=4000.0).contains(x));
    let kcal = num(v, "energy_kcal").map(|x| r1(x * k)).or_else(|| kj.map(|j| r1(j / 4.184))).filter(|x| (0.0..=950.0).contains(x));
    let salt = g("salt").or_else(|| num(v, "sodium_g").map(|na| (na * k * 2.5 * 100.0).round() / 100.0).filter(|x| (0.0..=100.0).contains(x)));
    let per100 = Nutrients { kcal, protein: g("protein"), carbs: g("carbs"), sugar: g("sugar"), fat: g("fat"), sat_fat: g("sat_fat"), fiber: g("fiber"), salt };
    let name = text(v, "name", 200);
    if name.is_empty() && per100.kcal.is_none() {
        bail!(peaka_core::tr!("na fotce se štítek nepodařilo přečíst"));
    }
    let package_g = num(v, "package_g").filter(|g| *g > 0.0 && *g <= 100_000.0).map(r1);
    let barcode = peaka_core::food::clean_barcode(&text(v, "barcode", 20)).unwrap_or_default();
    let portions = serving.map(|g| Portion { name: peaka_core::tr!("porce").into(), g: r1(g) }).into_iter().collect();
    Ok(LabelRead { food: Food { kind: "food".into(), name, brand: text(v, "brand", 100), barcode, per100, package_g, portions, ..Default::default() }, energy_kj: kj })
}

/// Přečte štítek; chyby nikdy neobsahují klíč ani fotky.
pub async fn read(http: &reqwest::Client, base: &str, key: Option<&str>, model: &str, images: &[String]) -> Result<LabelRead, CallError> {
    let v = llm::call(http, base, key, model, |strict| request_body(model, images, strict)).await?;
    let j = llm::content_json(&v).map_err(|e| CallError { message: e.to_string(), transient: false })?;
    parse(&j).map_err(|e| CallError { message: e.to_string(), transient: false })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stitek_na_100g() {
        let v = json!({"name": " Jogurt  bílý ", "brand": "Ukázka", "barcode": "4000000000013", "package_g": 150, "per": "100g", "serving_g": null,
            "energy_kj": 276, "energy_kcal": 66, "protein": 4.5, "carbs": "5,2", "sugar": 5.2, "fat": 3, "sat_fat": 2, "fiber": null, "salt": 0.12, "sodium_g": null});
        let r = parse(&v).unwrap();
        assert_eq!((r.food.name.as_str(), r.food.barcode.as_str(), r.food.package_g, r.energy_kj), ("Jogurt bílý", "4000000000013", Some(150.0), Some(276.0)));
        assert_eq!((r.food.per100.kcal, r.food.per100.carbs, r.food.per100.fiber), (Some(66.0), Some(5.2), None));
        assert!(peaka_core::food::label_warnings(&r.food.per100, r.energy_kj).iter().all(|w| w.fields == ["fiber"] || !w.fields.contains(&"kcal")));
    }

    #[test]
    fn porce_na_100g_a_sodik() {
        let v = json!({"name": "Tyčinka", "brand": null, "barcode": "123", "package_g": null, "per": "serving", "serving_g": 40,
            "energy_kj": null, "energy_kcal": 160, "protein": 4, "carbs": 24, "sugar": 10, "fat": 5, "sat_fat": 1, "fiber": 2, "salt": null, "sodium_g": 0.1});
        let r = parse(&v).unwrap();
        assert_eq!((r.food.per100.kcal, r.food.per100.protein, r.food.per100.salt), (Some(400.0), Some(10.0), Some(0.63)));
        assert_eq!((r.food.barcode.as_str(), r.food.portions[0].g), ("", 40.0), "neplatný kód se zahodí");
        // jen kJ
        let r = parse(&json!({"name": "X", "per": "100g", "energy_kj": 1046, "fat": 250})).unwrap();
        assert_eq!((r.food.per100.kcal, r.food.per100.fat), (Some(250.0), None));
        // porce bez hmotnosti, nic přečteného
        assert!(parse(&json!({"name": "X", "per": "serving", "energy_kcal": 100})).is_err());
        assert!(parse(&json!({"name": null, "per": "100g"})).is_err());
    }

    #[test]
    fn telo_pozadavku() {
        let b = request_body("gpt-4.1-mini", &["data:image/jpeg;base64,AAAA".into()], true);
        assert_eq!(b["messages"][1]["content"][1]["image_url"]["url"], "data:image/jpeg;base64,AAAA");
        assert_eq!(b["response_format"]["json_schema"]["strict"], true);
        assert_eq!(b["temperature"], 0.0);
        let loose = request_body("gpt-5-mini", &[], false);
        assert!(loose["messages"][0]["content"].as_str().unwrap().contains("JSON schema") && loose.get("temperature").is_none());
    }
}
