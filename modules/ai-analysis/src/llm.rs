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

fn language(lang: &str) -> &'static str {
    match lang {
        "en" => "English",
        _ => "Czech",
    }
}

/// Tělo požadavku. `strict = false` = jen `json_object` a schéma v promptu (starší lokální servery).
pub fn request_body(model: &str, lang: &str, summary: &Value, strict: bool) -> Value {
    let mut system = PROMPT.replace("{language}", language(lang));
    let response_format = if strict {
        json!({"type": "json_schema", "json_schema": {"name": "rozbor", "strict": true, "schema": schema()}})
    } else {
        system.push_str("\n\nJSON schema of the answer:\n");
        system.push_str(&schema().to_string());
        json!({"type": "json_object"})
    };
    json!({
        "model": model,
        "temperature": 0.3,
        "messages": [
            {"role": "system", "content": system},
            {"role": "user", "content": summary.to_string()},
        ],
        "response_format": response_format,
    })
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
    let url = format!("{base}/chat/completions");
    let mut r = auth(http.post(&url), key).json(&request_body(model, lang, summary, true)).send().await.map_err(|_| net_error())?;
    if r.status().as_u16() == 400 {
        // server nezná `json_schema` (starší Ollama apod.): jednou zkusit jen JSON
        r = auth(http.post(&url), key).json(&request_body(model, lang, summary, false)).send().await.map_err(|_| net_error())?;
    }
    if !r.status().is_success() {
        return Err(status_error(r.status().as_u16(), model));
    }
    let v: Value = r.json().await.map_err(|_| CallError { message: peaka_core::tr!("server modelu vrátil neplatnou odpověď").into(), transient: true })?;
    parse_response(&v, today).map_err(|e| CallError { message: e.to_string(), transient: false })
}

/// Obsah zprávy z odpovědi Chat Completions, převedený a zkontrolovaný.
pub fn parse_response(v: &Value, today: NaiveDate) -> Result<Analysis> {
    if v.pointer("/choices/0/message/refusal").and_then(|r| r.as_str()).is_some_and(|r| !r.is_empty()) {
        bail!(peaka_core::tr!("model rozbor odmítl"));
    }
    let content = v.pointer("/choices/0/message/content").and_then(|c| c.as_str()).context(peaka_core::tr!("odpověď modelu nemá obsah"))?;
    // některé lokální modely obalí JSON do ```json … ```
    let content = content.trim().trim_start_matches("```json").trim_start_matches("```").trim_end_matches("```").trim();
    let raw: Value = serde_json::from_str(content).context(peaka_core::tr!("model nevrátil platný JSON"))?;
    check(&raw, today)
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
    fn pozadavek() {
        let b = request_body("m", "en", &json!({"a": 1}), true);
        assert!(b.pointer("/messages/0/content").unwrap().as_str().unwrap().contains("English"));
        assert_eq!(b.pointer("/response_format/type").unwrap(), "json_schema");
        let b = request_body("m", "cs", &json!({}), false);
        assert_eq!(b.pointer("/response_format/type").unwrap(), "json_object");
        assert!(b.pointer("/messages/0/content").unwrap().as_str().unwrap().contains("Czech"));
    }
}
