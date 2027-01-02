//! Návrh receptury přes AI (#349): z popisu jídla („kuřecí nudlová polévka, velký talíř“) suroviny a gramy
//! jedné porce pro katalog hotových jídel.
//!
//! Model vrací jen složení, žádné nutriční hodnoty: ty spočítá jádro ze surovin ve vlastní databázi, aby
//! čísla nebyla vymyšlená. Odpověď je nedůvěryhodná, kontroluje ji jádro (`dishes::check_ai`).
use crate::llm::{self, CallError};
use peaka_core::dishes::{AiDish, AiPart, DraftVariant};
use serde_json::{json, Value};

const PROMPT: &str = "You help log meals in a Czech food diary. For the dish the user describes, list the typical ingredients of ONE portion \
as served in a Czech restaurant or home, with weights in grams: raw weight for meat and vegetables, cooked weight as served for side dishes \
(dumplings, boiled potatoes, cooked rice, cooked pasta), absorbed amount for frying oil. If the user gives a size or count, follow it. \
At most 15 ingredients; leave out salt, spices, herbs under 5 g and water. \
name: short Czech name of the dish. For each ingredient: label = short generic Czech name (e.g. \"hovězí maso\", \"mouka pšeničná hladká\"), \
query = 1 to 3 Czech words to search a Czech food composition database (no brands, no diacritics needed), \
en = English name as in the USDA FoodData Central database (e.g. \"beef, chuck, raw\"), g = grams in the portion. \
variants: up to 3 common variants of the same dish (portion size, a different side dish), each with grams for every ingredient in the same order \
(0 = not used); do not repeat the described dish itself. Never return calories or other nutrition values.";

pub fn schema() -> Value {
    let s = || json!({"type": "string"});
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["name", "parts", "variants"],
        "properties": {
            "name": s(),
            "parts": {"type": "array", "items": {
                "type": "object", "additionalProperties": false, "required": ["label", "query", "en", "g"],
                "properties": {"label": s(), "query": s(), "en": s(), "g": {"type": "number"}},
            }},
            "variants": {"type": "array", "items": {
                "type": "object", "additionalProperties": false, "required": ["name", "g"],
                "properties": {"name": s(), "g": {"type": "array", "items": {"type": "number"}}},
            }},
        }
    })
}

pub fn request_body(model: &str, text: &str, strict: bool) -> Value {
    let mut system = PROMPT.to_string();
    let response_format = if strict {
        json!({"type": "json_schema", "json_schema": {"name": "receptura", "strict": true, "schema": schema()}})
    } else {
        system.push_str("\n\nJSON schema of the answer:\n");
        system.push_str(&schema().to_string());
        json!({"type": "json_object"})
    };
    let mut b = json!({
        "model": model,
        "messages": [{"role": "system", "content": system}, {"role": "user", "content": format!("Dish: {text}")}],
        "response_format": response_format,
    });
    if !llm::fixed_temperature(model) {
        b["temperature"] = json!(0.2);
    }
    b
}

fn num(v: &Value) -> f64 {
    match v {
        Value::Number(n) => n.as_f64().unwrap_or(0.0),
        Value::String(s) => s.trim().replace(',', ".").parse().unwrap_or(0.0),
        _ => 0.0,
    }
}

fn text(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or_default().to_string()
}

/// Odpověď modelu → návrh (čísla jako číslo i text; zbytek zkontroluje jádro).
pub fn parse(v: &Value) -> AiDish {
    let arr = |k: &str| v.get(k).and_then(Value::as_array).cloned().unwrap_or_default();
    AiDish {
        name: text(v, "name"),
        parts: arr("parts").iter().map(|p| AiPart { label: text(p, "label"), query: text(p, "query"), en: text(p, "en"), g: p.get("g").map(num).unwrap_or(0.0) }).collect(),
        variants: arr("variants")
            .iter()
            .map(|x| DraftVariant { name: text(x, "name"), g: x.get("g").and_then(Value::as_array).map(|a| a.iter().map(num).collect()).unwrap_or_default() })
            .collect(),
    }
}

/// Navrhne recepturu; chyby nikdy neobsahují klíč.
pub async fn draft(http: &reqwest::Client, base: &str, key: Option<&str>, model: &str, text: &str) -> Result<AiDish, CallError> {
    let v = llm::call(http, base, key, model, |strict| request_body(model, text, strict)).await?;
    let j = llm::content_json(&v).map_err(|e| CallError { message: e.to_string(), transient: false })?;
    Ok(parse(&j))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn odpoved_a_telo() {
        let v = json!({"name": "Kuřecí polévka", "parts": [{"label": "kuřecí maso", "query": "kureci maso", "en": "chicken, raw", "g": 60},
            {"label": "nudle", "query": "nudle", "en": "noodles", "g": "40,5"}], "variants": [{"name": "velký talíř", "g": [90, "60"]}]});
        let d = parse(&v);
        assert_eq!((d.name.as_str(), d.parts[1].g, d.variants[0].g.clone()), ("Kuřecí polévka", 40.5, vec![90.0, 60.0]));
        assert!(parse(&json!({"foo": 1})).parts.is_empty());
        let b = request_body("gpt-4.1-mini", "guláš", true);
        assert_eq!(b["messages"][1]["content"], "Dish: guláš");
        assert_eq!(b["response_format"]["json_schema"]["name"], "receptura");
        assert!(request_body("gpt-5-mini", "x", false)["messages"][0]["content"].as_str().unwrap().contains("JSON schema"));
    }
}
