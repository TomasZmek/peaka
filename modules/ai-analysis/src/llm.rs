//! Volání modelu přes API kompatibilní s OpenAI (OpenAI, Ollama, LM Studio…) a kontrola výstupu.
//!
//! Do modelu jde jen systémový prompt a souhrn ze [`crate::summary`]. Výstup je nedůvěryhodný
//! text: [`check`] ho ořízne na pevné meze a povolené hodnoty, web ho jen zobrazí jako text.
use anyhow::{bail, Context, Result};
use chrono::{Duration as Days, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;

pub const OPENAI: &str = "https://api.openai.com/v1";
pub const PROMPT: &str = include_str!("prompt.txt");
/// Prompt rozboru jednoho tréninku (#316).
pub const PROMPT_ACTIVITY: &str = include_str!("prompt_activity.txt");

const MAX_SUMMARY: usize = 900;
const MAX_ITEM: usize = 300;
const MAX_HEADLINE: usize = 160;
const MAX_RISKS: usize = 5;
const MAX_RECS: usize = 7;

/// Zkontrolovaný rozbor, jak se uloží a pošle webu.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Analysis {
    /// `good`, `ok`, `caution`, `warning`
    pub status: String,
    pub headline: String,
    pub summary: String,
    pub risks: Vec<Risk>,
    pub recommendations: Vec<Rec>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Risk {
    /// `overload`, `illness`, `sleep`, `undertraining`, `injury`, `other`
    pub kind: String,
    /// `low`, `medium`, `high`
    pub level: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Rec {
    /// Den `YYYY-MM-DD` v příštím týdnu, nebo prázdné = obecně.
    pub date: String,
    pub text: String,
}

/// Zkontrolovaný rozbor jednoho tréninku (#316).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ActAnalysis {
    /// `good`, `ok`, `caution`, `warning`
    pub status: String,
    pub headline: String,
    pub summary: String,
    pub positives: Vec<String>,
    pub concerns: Vec<String>,
    pub tips: Vec<String>,
}

const MAX_POINTS: usize = 3;
/// Tipů o jeden víc: odpověď na praktický problém z poznámky i rada k tréninku (#337).
const MAX_TIPS: usize = 4;

/// JSON schéma odpovědi k rozboru tréninku.
pub fn schema_activity() -> Value {
    let list = json!({"type": "array", "items": {"type": "string"}});
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["status", "headline", "summary", "positives", "concerns", "tips"],
        "properties": {
            "status": {"type": "string", "enum": STATUS},
            "headline": {"type": "string"},
            "summary": {"type": "string"},
            "positives": list, "concerns": list, "tips": list,
        }
    })
}

const STATUS: &[&str] = &["good", "ok", "caution", "warning"];
const KINDS: &[&str] = &["overload", "illness", "sleep", "undertraining", "injury", "other"];
const LEVELS: &[&str] = &["low", "medium", "high"];

/// JSON schéma odpovědi (režim `strict`: vše povinné).
pub fn schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["status", "headline", "summary", "risks", "recommendations"],
        "properties": {
            "status": {"type": "string", "enum": STATUS},
            "headline": {"type": "string"},
            "summary": {"type": "string"},
            "risks": {"type": "array", "items": {
                "type": "object", "additionalProperties": false, "required": ["kind", "level", "text"],
                "properties": {
                    "kind": {"type": "string", "enum": KINDS},
                    "level": {"type": "string", "enum": LEVELS},
                    "text": {"type": "string"},
                }
            }},
            "recommendations": {"type": "array", "items": {
                "type": "object", "additionalProperties": false, "required": ["date", "text"],
                "properties": {
                    "date": {"type": ["string", "null"]},
                    "text": {"type": "string"},
                }
            }},
        }
    })
}

/// Jazyk výstupu; česky s tykáním jako zbytek Peaky (#317).
fn language(lang: &str) -> &'static str {
    match lang {
        "en" => "English",
        _ => "Czech (čeština, never Slovak), addressing the runner informally in the second person singular (tykání, e.g. \"běžel jsi\", \"zkus\"), never formally (no vykání)",
    }
}

/// Tělo požadavku týdenního rozboru. `strict = false` = jen `json_object` a schéma v promptu (starší lokální servery).
pub fn request_body(model: &str, lang: &str, summary: &Value, strict: bool) -> Value {
    body(PROMPT, "rozbor", schema(), model, lang, summary, strict)
}

/// Tělo požadavku rozboru jednoho tréninku.
pub fn request_body_activity(model: &str, lang: &str, summary: &Value, strict: bool) -> Value {
    body(PROMPT_ACTIVITY, "rozbor_treninku", schema_activity(), model, lang, summary, strict)
}

fn body(prompt: &str, name: &str, schema: Value, model: &str, lang: &str, summary: &Value, strict: bool) -> Value {
    body_with(prompt, name, schema, model, lang, summary, strict, false)
}

/// Modely gpt-5 a o-série přijímají jen výchozí `temperature` (jiná hodnota = HTTP 400).
pub(crate) fn fixed_temperature(model: &str) -> bool {
    let m = model.rsplit('/').next().unwrap_or(model);
    m.starts_with("gpt-5") || m.len() > 1 && m.starts_with('o') && m.as_bytes()[1].is_ascii_digit()
}

/// Odpověď ve špatném jazyce (#333): v češtině slovenská písmena (ä ô ĺ ľ ŕ) bez českých (ě ř ů).
pub fn wrong_language(lang: &str, text: &str) -> bool {
    if lang == "en" {
        return false;
    }
    let t = text.to_lowercase();
    let has = |cs: &str| t.chars().any(|c| cs.contains(c));
    has("äôĺľŕ") && !has("ěřů")
}

#[allow(clippy::too_many_arguments)]
fn body_with(prompt: &str, name: &str, schema: Value, model: &str, lang: &str, summary: &Value, strict: bool, again: bool) -> Value {
    let mut system = prompt.replace("{language}", language(lang));
    if again {
        system.push_str(&format!("\n\nYour previous answer was not in the required language. Write every text field in {} only.", language(lang)));
    }
    let response_format = if strict {
        json!({"type": "json_schema", "json_schema": {"name": name, "strict": true, "schema": schema}})
    } else {
        system.push_str("\n\nJSON schema of the answer:\n");
        system.push_str(&schema.to_string());
        json!({"type": "json_object"})
    };
    let mut b = json!({
        "model": model,
        "messages": [
            {"role": "system", "content": system},
            {"role": "user", "content": summary.to_string()},
        ],
        "response_format": response_format,
    });
    if !fixed_temperature(model) {
        b["temperature"] = json!(0.3);
    }
    b
}

/// Chyba volání: `transient` = zkusit příště znovu (síť, limit), jinak problém nastavení.
#[derive(Debug)]
pub struct CallError {
    pub message: String,
    pub transient: bool,
}

impl std::fmt::Display for CallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

fn status_error(code: u16, model: &str) -> CallError {
    let (message, transient) = match code {
        401 => (peaka_core::tr!("server modelu odmítl klíč (neplatný nebo zrušený klíč)").to_string(), false),
        403 => (peaka_core::tr!("server modelu odmítl přístup (klíč nemá oprávnění k modelu)").to_string(), false),
        404 => (peaka_core::trf!("model {model} na serveru není (nebo špatná adresa API)"), false),
        429 => (peaka_core::tr!("server modelu hlásí limit požadavků nebo došel kredit").to_string(), true),
        c if c >= 500 => (peaka_core::trf!("server modelu je dočasně nedostupný (HTTP {c})"), true),
        c => (peaka_core::trf!("server modelu vrátil HTTP {c}"), false),
    };
    CallError { message, transient }
}

fn net_error() -> CallError {
    CallError { message: peaka_core::tr!("server modelu není dostupný (síť nebo adresa)").into(), transient: true }
}

pub fn client() -> reqwest::Client {
    // lokální modely na NASu bývají pomalé
    reqwest::Client::builder().timeout(Duration::from_secs(300)).redirect(reqwest::redirect::Policy::none()).build().unwrap_or_default()
}

/// Adresa API: jen http(s), bez přihlašovacích údajů v URL, bez koncového lomítka.
pub fn normalize_base(base: &str) -> Option<String> {
    let base = base.trim().trim_end_matches('/');
    let u = reqwest::Url::parse(base).ok()?;
    let ok = matches!(u.scheme(), "http" | "https") && u.host_str().is_some() && u.username().is_empty() && u.password().is_none() && u.query().is_none() && u.fragment().is_none();
    ok.then(|| base.to_string())
}

/// OpenAI (a jiné veřejné služby) klíč potřebují; lokální server ho mít nemusí.
pub fn needs_key(base: &str) -> bool {
    reqwest::Url::parse(base).ok().and_then(|u| u.host_str().map(|h| h == "api.openai.com")).unwrap_or(false)
}

fn auth(req: reqwest::RequestBuilder, key: Option<&str>) -> reqwest::RequestBuilder {
    match key.filter(|k| !k.is_empty()) {
        Some(k) => req.bearer_auth(k),
        None => req,
    }
}

/// Ověří spojení: model musí být na serveru (`GET /models`, nic se neplatí).
pub async fn verify(http: &reqwest::Client, base: &str, key: Option<&str>, model: &str) -> Result<(), CallError> {
    let r = auth(http.get(format!("{base}/models")), key).send().await.map_err(|_| net_error())?;
    if !r.status().is_success() {
        return Err(status_error(r.status().as_u16(), model));
    }
    let v: Value = r.json().await.map_err(|_| CallError { message: peaka_core::tr!("server modelu vrátil neplatnou odpověď").into(), transient: false })?;
    let ids: Vec<&str> = v.pointer("/data").and_then(|d| d.as_array()).map(|a| a.iter().filter_map(|m| m.get("id").and_then(|i| i.as_str())).collect()).unwrap_or_default();
    // Ollama jmenuje modely i s „:latest“
    if ids.iter().any(|i| *i == model || i.strip_suffix(":latest") == Some(model)) {
        Ok(())
    } else {
        Err(status_error(404, model))
    }
}

/// Zavolá model a vrátí zkontrolovaný rozbor. Chyby nikdy neobsahují klíč ani tělo požadavku.
pub async fn analyze(http: &reqwest::Client, base: &str, key: Option<&str>, model: &str, lang: &str, summary: &Value, today: NaiveDate) -> Result<Analysis, CallError> {
    let mut v = call(http, base, key, model, |strict| request_body(model, lang, summary, strict)).await?;
    if wrong_language(lang, &content_text(&v)) {
        v = call(http, base, key, model, |strict| body_with(PROMPT, "rozbor", schema(), model, lang, summary, strict, true)).await?;
    }
    parse_response(&v, today).map_err(|e| CallError { message: e.to_string(), transient: false })
}

/// Rozbor jednoho tréninku (#316).
pub async fn analyze_activity(http: &reqwest::Client, base: &str, key: Option<&str>, model: &str, lang: &str, summary: &Value) -> Result<ActAnalysis, CallError> {
    let mut v = call(http, base, key, model, |strict| request_body_activity(model, lang, summary, strict)).await?;
    // slabší model občas sklouzne do slovenštiny: jednou zopakovat s důraznějším pokynem (#333)
    if wrong_language(lang, &content_text(&v)) {
        v = call(http, base, key, model, |strict| body_with(PROMPT_ACTIVITY, "rozbor_treninku", schema_activity(), model, lang, summary, strict, true)).await?;
    }
    parse_activity(&v).map_err(|e| CallError { message: e.to_string(), transient: false })
}

pub(crate) async fn call(http: &reqwest::Client, base: &str, key: Option<&str>, model: &str, body: impl Fn(bool) -> Value) -> Result<Value, CallError> {
    let url = format!("{base}/chat/completions");
    let mut r = auth(http.post(&url), key).json(&body(true)).send().await.map_err(|_| net_error())?;
    if r.status().as_u16() == 400 {
        // server nezná `json_schema` (starší Ollama apod.): jednou zkusit jen JSON
        r = auth(http.post(&url), key).json(&body(false)).send().await.map_err(|_| net_error())?;
    }
    if !r.status().is_success() {
        return Err(status_error(r.status().as_u16(), model));
    }
    r.json().await.map_err(|_| CallError { message: peaka_core::tr!("server modelu vrátil neplatnou odpověď").into(), transient: true })
}

fn content_text(v: &Value) -> String {
    v.pointer("/choices/0/message/content").and_then(|c| c.as_str()).unwrap_or("").to_string()
}

/// JSON z obsahu zprávy odpovědi Chat Completions.
pub(crate) fn content_json(v: &Value) -> Result<Value> {
    if v.pointer("/choices/0/message/refusal").and_then(|r| r.as_str()).is_some_and(|r| !r.is_empty()) {
        bail!(peaka_core::tr!("model rozbor odmítl"));
    }
    let content = v.pointer("/choices/0/message/content").and_then(|c| c.as_str()).context(peaka_core::tr!("odpověď modelu nemá obsah"))?;
    // některé lokální modely obalí JSON do ```json … ```
    let content = content.trim().trim_start_matches("```json").trim_start_matches("```").trim_end_matches("```").trim();
    serde_json::from_str(content).context(peaka_core::tr!("model nevrátil platný JSON"))
}

/// Odpověď k rozboru tréninku, převedená a zkontrolovaná.
pub fn parse_activity(v: &Value) -> Result<ActAnalysis> {
    check_activity(&content_json(v)?)
}

/// Ořízne výstup rozboru tréninku na meze.
pub fn check_activity(raw: &Value) -> Result<ActAnalysis> {
    let summary = text(raw.get("summary"), MAX_SUMMARY);
    if summary.is_empty() {
        bail!(peaka_core::tr!("model vrátil prázdný rozbor"));
    }
    let list_n = |k: &str, n: usize| -> Vec<String> {
        raw.get(k).and_then(|a| a.as_array()).map(|a| a.iter().map(|x| text(Some(x), MAX_ITEM)).filter(|t| !t.is_empty()).take(n).collect()).unwrap_or_default()
    };
    let list = |k: &str| list_n(k, MAX_POINTS);
    Ok(ActAnalysis {
        status: pick(raw.get("status"), STATUS, "ok"),
        headline: text(raw.get("headline"), MAX_HEADLINE),
        summary,
        positives: list("positives"),
        concerns: list("concerns"),
        tips: list_n("tips", MAX_TIPS),
    })
}

/// Obsah zprávy z odpovědi Chat Completions, převedený a zkontrolovaný.
pub fn parse_response(v: &Value, today: NaiveDate) -> Result<Analysis> {
    check(&content_json(v)?, today)
}

/// Text bez řídicích znaků (kromě konců řádků), oříznutý na `max` znaků.
fn text(v: Option<&Value>, max: usize) -> String {
    let s = v.and_then(|v| v.as_str()).unwrap_or("");
    let s: String = s.chars().filter(|c| !c.is_control() || *c == '\n').collect();
    let s = s.trim();
    if s.chars().count() > max {
        s.chars().take(max - 1).collect::<String>().trim_end().to_string() + "…"
    } else {
        s.to_string()
    }
}

fn pick(v: Option<&Value>, allowed: &[&str], default: &str) -> String {
    v.and_then(|v| v.as_str()).filter(|s| allowed.contains(s)).unwrap_or(default).to_string()
}

/// Ořízne výstup modelu na meze: povolené hodnoty, délky, počty a dny jen v příštím týdnu.
pub fn check(raw: &Value, today: NaiveDate) -> Result<Analysis> {
    let summary = text(raw.get("summary"), MAX_SUMMARY);
    if summary.is_empty() {
        bail!(peaka_core::tr!("model vrátil prázdný rozbor"));
    }
    let list = |k: &str| raw.get(k).and_then(|a| a.as_array()).cloned().unwrap_or_default();
    let risks = list("risks")
        .iter()
        .map(|r| Risk { kind: pick(r.get("kind"), KINDS, "other"), level: pick(r.get("level"), LEVELS, "low"), text: text(r.get("text"), MAX_ITEM) })
        .filter(|r| !r.text.is_empty())
        .take(MAX_RISKS)
        .collect();
    let recommendations = list("recommendations")
        .iter()
        .map(|r| {
            let date = r
                .get("date")
                .and_then(|d| d.as_str())
                .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
                .filter(|d| *d >= today && *d < today + Days::days(8))
                .map(|d| d.to_string())
                .unwrap_or_default();
            Rec { date, text: text(r.get("text"), MAX_ITEM) }
        })
        .filter(|r| !r.text.is_empty())
        .take(MAX_RECS)
        .collect();
    Ok(Analysis { status: pick(raw.get("status"), STATUS, "ok"), headline: text(raw.get("headline"), MAX_HEADLINE), summary, risks, recommendations })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kontrola_vystupu() {
        let today = NaiveDate::from_ymd_opt(2026, 3, 18).unwrap();
        let raw = json!({
            "status": "panic",
            "headline": "Dobrý týden",
            "summary": format!("{}\u{7}", "a".repeat(2000)),
            "risks": [{"kind": "sleep", "level": "high", "text": "Málo spánku"}, {"kind": "hack", "level": "x", "text": "jiné"}, {"kind": "sleep", "level": "low", "text": ""}],
            "recommendations": [{"date": "2026-03-19", "text": "Volno"}, {"date": "2025-01-01", "text": "staré"}, {"date": null, "text": "Pij"}],
        });
        let a = check(&raw, today).unwrap();
        assert_eq!(a.status, "ok");
        assert_eq!(a.summary.chars().count(), MAX_SUMMARY);
        assert!(!a.summary.contains('\u{7}'));
        assert_eq!(a.risks.len(), 2);
        assert_eq!((a.risks[1].kind.as_str(), a.risks[1].level.as_str()), ("other", "low"));
        assert_eq!(a.recommendations.iter().map(|r| r.date.as_str()).collect::<Vec<_>>(), ["2026-03-19", "", ""]);
        assert!(check(&json!({"summary": " "}), today).is_err());
    }

    #[test]
    fn odpoved_v_markdownu() {
        let today = NaiveDate::from_ymd_opt(2026, 3, 18).unwrap();
        let v = json!({"choices": [{"message": {"content": "```json\n{\"status\":\"good\",\"headline\":\"h\",\"summary\":\"s\",\"risks\":[],\"recommendations\":[]}\n```"}}]});
        assert_eq!(parse_response(&v, today).unwrap().status, "good");
        assert!(parse_response(&json!({"choices": [{"message": {"refusal": "ne"}}]}), today).is_err());
    }

    #[test]
    fn adresa_api() {
        assert_eq!(normalize_base("http://nas.local:11434/v1/").as_deref(), Some("http://nas.local:11434/v1"));
        assert_eq!(normalize_base("https://api.openai.com/v1").as_deref(), Some(OPENAI));
        assert!(normalize_base("file:///etc/passwd").is_none());
        assert!(normalize_base("http://user:pw@host/v1").is_none());
        assert!(normalize_base("nesmysl").is_none());
        assert!(needs_key(OPENAI) && !needs_key("http://192.168.1.5:11434/v1"));
    }

    #[test]
    fn jazyk_a_teplota() {
        assert!(wrong_language("cs", "Tréning bol vykonaný podľa plánu, dĺžka 10 km."));
        assert!(!wrong_language("cs", "Trénink proběhl podle plánu, úseky byly vyrovnané."));
        assert!(!wrong_language("cs", "10 km, Z3"));
        assert!(!wrong_language("en", "dĺžka"));
        let s = json!({"a": 1});
        for (m, t) in [("gpt-4o-mini", true), ("gpt-4.1-mini", true), ("gpt-5-mini", false), ("o4-mini", false), ("ollama", true), ("llama3.1", true)] {
            assert_eq!(request_body_activity(m, "cs", &s, true).get("temperature").is_some(), t, "{m}");
        }
        let again = body_with(PROMPT_ACTIVITY, "x", schema_activity(), "m", "cs", &s, true, true);
        assert!(again.pointer("/messages/0/content").and_then(|c| c.as_str()).unwrap().contains("not in the required language"));
    }

    #[test]
    fn pozadavek() {
        let b = request_body("m", "en", &json!({"a": 1}), true);
        assert!(b.pointer("/messages/0/content").unwrap().as_str().unwrap().contains("English"));
        assert_eq!(b.pointer("/response_format/type").unwrap(), "json_schema");
        let b = request_body("m", "cs", &json!({}), false);
        assert_eq!(b.pointer("/response_format/type").unwrap(), "json_object");
        let sys = b.pointer("/messages/0/content").unwrap().as_str().unwrap();
        assert!(sys.contains("Czech") && sys.contains("tykání"), "česky s tykáním (#317)");
        assert!(sys.contains("never Slovak"));
        let b = request_body_activity("m", "cs", &json!({}), true);
        assert_eq!(b.pointer("/response_format/json_schema/name").unwrap(), "rozbor_treninku");
        assert!(b.pointer("/messages/0/content").unwrap().as_str().unwrap().contains("similar workouts"));
    }

    #[test]
    fn kontrola_rozboru_treninku() {
        let raw = json!({"status": "x", "headline": "Dobré intervaly", "summary": "Rychlejší o 5 s/km.", "positives": ["a", "", "b", "c", "d"], "concerns": "není pole", "tips": ["Zkus"]});
        let a = check_activity(&raw).unwrap();
        assert_eq!(a.status, "ok");
        assert_eq!(a.positives, ["a", "b", "c"]);
        assert!(a.concerns.is_empty());
        assert_eq!(a.tips, ["Zkus"]);
        let four = check_activity(&json!({"summary": "x", "tips": ["a", "b", "c", "d", "e"]})).unwrap();
        assert_eq!(four.tips.len(), 4, "tipy až 4 (#337)");
        let sys = request_body_activity("m", "cs", &json!({}), true)["messages"][0]["content"].as_str().unwrap().to_string();
        assert!(sys.contains("Respond to every concrete point") && sys.contains("blister"));
        assert!(check_activity(&json!({"summary": ""})).is_err());
    }
}
