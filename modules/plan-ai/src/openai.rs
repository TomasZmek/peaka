//! Volání OpenAI (Chat Completions s vynuceným JSON schématem) a kontrola výstupu.
//!
//! Do modelu jde jen systémový prompt a text plánu, nic dalšího (žádné jméno, zóny ani data).
//! Výstup modelu je nedůvěryhodný: [`to_workout`] ho převede na `workout::Workout` jen tehdy,
//! když projde stejnými mezemi jako dřívější převod v n8n.
use anyhow::{bail, Context, Result};
use regex::Regex;
use peaka_core::workout::{Approx, Kind, Step, Workout};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::HashSet, sync::LazyLock, time::Duration};

pub const DEFAULT_BASE: &str = "https://api.openai.com/v1";
pub const PROMPT: &str = include_str!("prompt.txt");

/// Výstup modelu podle [`schema`].
#[derive(Deserialize, Debug, Clone, PartialEq)]
pub struct AiOut {
    pub status: String,
    pub reason: String,
    pub name: String,
    pub steps: Vec<AiStep>,
}

#[derive(Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AiStep {
    pub kind: String,
    pub end: String,
    pub meters: Option<f64>,
    pub seconds: Option<f64>,
    pub pace_fast: Option<String>,
    pub pace_slow: Option<String>,
    pub pace_approx: Option<String>,
    pub note: Option<String>,
    #[serde(default)]
    pub repeats: Option<f64>,
    #[serde(default)]
    pub steps: Option<Vec<AiStep>>,
}

fn step_schema(nested: bool) -> Value {
    let kinds: &[&str] = if nested {
        &["warmup", "interval", "recovery", "rest", "cooldown", "other"]
    } else {
        &["warmup", "interval", "recovery", "rest", "cooldown", "other", "repeat"]
    };
    let ends: &[&str] = if nested { &["distance", "time", "lap"] } else { &["distance", "time", "lap", "iterations"] };
    let mut props = json!({
        "kind": {"type": "string", "enum": kinds},
        "end": {"type": "string", "enum": ends},
        "meters": {"type": ["number", "null"]},
        "seconds": {"type": ["number", "null"]},
        "paceFast": {"type": ["string", "null"]},
        "paceSlow": {"type": ["string", "null"]},
        "paceApprox": {"type": ["string", "null"], "enum": ["plus", "about", null]},
        "note": {"type": ["string", "null"]},
    });
    let mut required = vec!["kind", "end", "meters", "seconds", "paceFast", "paceSlow", "paceApprox", "note"];
    if !nested {
        props["repeats"] = json!({"type": ["number", "null"]});
        props["steps"] = json!({"type": ["array", "null"], "items": step_schema(true)});
        required.extend(["repeats", "steps"]);
    }
    json!({"type": "object", "additionalProperties": false, "required": required, "properties": props})
}

/// JSON schéma odpovědi (režim `strict`: všechny položky povinné, nepoužité `null`).
pub fn schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["status", "reason", "name", "steps"],
        "properties": {
            "status": {"type": "string", "enum": ["OK", "NEEDS_REVIEW"]},
            "reason": {"type": "string"},
            "name": {"type": "string"},
            "steps": {"type": "array", "items": step_schema(false)},
        }
    })
}

pub fn request_body(model: &str, text: &str) -> Value {
    json!({
        "model": model,
        "temperature": 0,
        "messages": [
            {"role": "system", "content": PROMPT},
            {"role": "user", "content": text},
        ],
        "response_format": {
            "type": "json_schema",
            "json_schema": {"name": "trenink", "strict": true, "schema": schema()},
        },
    })
}

/// Chyba volání: `transient` = zkusit příště znovu (síť, limit), jinak problém klíče nebo modelu.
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
        401 => (peaka_core::tr!("OpenAI klíč odmítl (neplatný nebo zrušený klíč)").to_string(), false),
        403 => (peaka_core::tr!("OpenAI odmítl přístup (klíč nemá oprávnění k modelu nebo API)").to_string(), false),
        404 => (peaka_core::trf!("model {model} není pro tento klíč dostupný"), false),
        429 => (peaka_core::tr!("OpenAI hlásí limit požadavků nebo došel kredit").to_string(), true),
        c if c >= 500 => (peaka_core::trf!("OpenAI je dočasně nedostupné (HTTP {c})"), true),
        c => (peaka_core::trf!("OpenAI vrátilo HTTP {c}"), false),
    };
    CallError { message, transient }
}

pub fn client() -> reqwest::Client {
    reqwest::Client::builder().timeout(Duration::from_secs(90)).build().unwrap_or_default()
}

/// Ověří klíč: model musí být pro klíč dostupný (`GET /models/{model}`, nic se neplatí).
pub async fn verify(http: &reqwest::Client, base: &str, key: &str, model: &str) -> Result<(), CallError> {
    let url = format!("{}/models/{}", base.trim_end_matches('/'), model);
    let r = http.get(url).bearer_auth(key).send().await.map_err(|_| CallError { message: peaka_core::tr!("OpenAI není dostupné (síť)").into(), transient: true })?;
    if r.status().is_success() {
        Ok(())
    } else {
        Err(status_error(r.status().as_u16(), model))
    }
}

/// Převede jeden text plánu. Chyby nikdy neobsahují klíč ani tělo požadavku.
pub async fn convert(http: &reqwest::Client, base: &str, key: &str, model: &str, text: &str) -> Result<AiOut, CallError> {
    let url = format!("{}/chat/completions", base.trim_end_matches('/'));
    let net = |_| CallError { message: peaka_core::tr!("OpenAI není dostupné (síť)").into(), transient: true };
    let r = http.post(url).bearer_auth(key).json(&request_body(model, text)).send().await.map_err(net)?;
    if !r.status().is_success() {
        return Err(status_error(r.status().as_u16(), model));
    }
    let v: Value = r.json().await.map_err(|_| CallError { message: peaka_core::tr!("OpenAI vrátilo neplatnou odpověď").into(), transient: true })?;
    parse_response(&v).map_err(|e| CallError { message: e.to_string(), transient: false })
}

/// Obsah zprávy z odpovědi Chat Completions.
pub fn parse_response(v: &Value) -> Result<AiOut> {
    let msg = v.pointer("/choices/0/message").context(peaka_core::tr!("odpověď AI bez zprávy"))?;
    if let Some(r) = msg.get("refusal").and_then(Value::as_str).filter(|r| !r.is_empty()) {
        bail!(peaka_core::trf!("AI převod odmítla: {r}"));
    }
    let content = msg.get("content").and_then(Value::as_str).context(peaka_core::tr!("odpověď AI bez obsahu"))?;
    serde_json::from_str(content).context(peaka_core::tr!("odpověď AI neodpovídá schématu"))
}

fn pace(v: &str) -> Result<u32> {
    let (m, s) = v.split_once(':').with_context(|| peaka_core::trf!("neplatné tempo {v}"))?;
    let (m, s): (u32, u32) = (m.parse().with_context(|| peaka_core::trf!("neplatné tempo {v}"))?, s.parse().with_context(|| peaka_core::trf!("neplatné tempo {v}"))?);
    if s > 59 || v.split_once(':').is_some_and(|(_, s)| s.len() != 2) {
        bail!(peaka_core::trf!("neplatné tempo {v}"));
    }
    let t = m * 60 + s;
    if !(150..=720).contains(&t) {
        bail!("tempo mimo rozsah {v}");
    }
    Ok(t)
}

fn step(s: &AiStep, used: &mut HashSet<String>) -> Result<Step> {
    let kind = match s.kind.as_str() {
        "warmup" => Kind::Warmup,
        "interval" => Kind::Interval,
        "recovery" => Kind::Recovery,
        "rest" => Kind::Rest,
        "cooldown" => Kind::Cooldown,
        "other" => Kind::Other,
        k => bail!(peaka_core::trf!("neznámý typ kroku {k}")),
    };
    let mut out = match s.end.as_str() {
        "distance" => {
            let m = s.meters.unwrap_or(0.0);
            if !(50.0..=60000.0).contains(&m) {
                bail!(peaka_core::trf!("vzdálenost mimo rozsah: {m}"));
            }
            Step::distance(kind, m)
        }
        "time" => {
            let t = s.seconds.unwrap_or(0.0);
            if !(5.0..=14400.0).contains(&t) {
                bail!(peaka_core::trf!("čas mimo rozsah: {t}"));
            }
            Step::time(kind, t)
        }
        "lap" => Step::lap(kind),
        e => bail!(peaka_core::trf!("neznámá délka kroku {e}")),
    };
    if s.pace_fast.is_some() || s.pace_slow.is_some() {
        let f = s.pace_fast.as_deref().or(s.pace_slow.as_deref()).unwrap_or_default();
        let w = s.pace_slow.as_deref().or(s.pace_fast.as_deref()).unwrap_or_default();
        used.insert(f.to_string());
        used.insert(w.to_string());
        let approx = match s.pace_approx.as_deref() {
            Some("plus") => Some(Approx::Plus),
            Some("about") => Some(Approx::About),
            _ => None,
        };
        out = out.pace(pace(f)?, pace(w)?, approx);
    }
    if let Some(n) = s.note.as_deref() {
        out = out.note(n.chars().take(100).collect::<String>());
    }
    Ok(out)
}

static PACE_IN_TEXT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(^|[^\d:])(\d{1,2}):([0-5]\d)($|[^\d:])").unwrap());

/// Výstup modelu → trénink. `Err` = ke kontrole s důvodem (model to neumí, nebo výstup nesedí).
pub fn to_workout(ai: &AiOut, text: &str) -> Result<Workout, String> {
    if ai.status != "OK" {
        let r = ai.reason.trim();
        return Err(if r.is_empty() { peaka_core::tr!("AI trénink jednoznačně nepřevedla").into() } else { format!("AI: {r}") });
    }
    let name: String = ai.name.trim().chars().take(80).collect();
    if name.is_empty() || ai.steps.is_empty() {
        return Err(peaka_core::tr!("AI nevrátila název nebo kroky").into());
    }
    let mut used = HashSet::new();
    let mut steps = vec![];
    for s in &ai.steps {
        let st = if s.kind == "repeat" {
            let n = s.repeats.unwrap_or(0.0);
            if n.fract() != 0.0 || !(1.0..=50.0).contains(&n) {
                return Err(peaka_core::trf!("neplatný počet opakování: {n}"));
            }
            let inner = s.steps.as_deref().unwrap_or_default();
            if inner.is_empty() {
                return Err(peaka_core::tr!("opakování bez kroků").into());
            }
            let inner = inner.iter().map(|x| step(x, &mut used)).collect::<Result<Vec<_>>>().map_err(|e| e.to_string())?;
            let mut r = Step::repeat(n as u32, inner);
            if let Some(note) = s.note.as_deref() {
                r = r.note(note.chars().take(100).collect::<String>());
            }
            r
        } else {
            step(s, &mut used).map_err(|e| e.to_string())?
        };
        steps.push(st);
    }
    let w = Workout { name, steps };
    if w.est_meters() > 60000.0 {
        return Err(peaka_core::tr!("celková vzdálenost přesahuje 60 km").into());
    }
    // Každé tempo z textu (m:ss v rozsahu 2:30–11:59) musí být cílem některého kroku.
    for c in PACE_IN_TEXT.captures_iter(text) {
        let t = format!("{}:{}", &c[2], &c[3]);
        let sec = c[2].parse::<u32>().unwrap_or(0) * 60 + c[3].parse::<u32>().unwrap_or(0);
        if (150..720).contains(&sec) && !used.contains(&t) {
            return Err(peaka_core::trf!("tempo {t} z plánu není cílem žádného kroku"));
        }
    }
    Ok(w)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(kind: &str, end: &str) -> AiStep {
        AiStep { kind: kind.into(), end: end.into(), meters: None, seconds: None, pace_fast: None, pace_slow: None, pace_approx: None, note: None, repeats: None, steps: None }
    }

    fn sample() -> AiOut {
        let mut wu = s("warmup", "distance");
        wu.meters = Some(2000.0);
        let mut iv = s("interval", "distance");
        iv.meters = Some(1000.0);
        iv.pace_fast = Some("5:35".into());
        iv.pace_slow = Some("5:40".into());
        let mut rest = s("rest", "time");
        rest.seconds = Some(120.0);
        let mut rep = s("repeat", "iterations");
        rep.repeats = Some(5.0);
        rep.steps = Some(vec![iv, rest]);
        let mut cd = s("cooldown", "distance");
        cd.meters = Some(2000.0);
        cd.pace_fast = Some("6:45".into());
        cd.pace_slow = Some("6:45".into());
        cd.pace_approx = Some("plus".into());
        AiOut { status: "OK".into(), reason: String::new(), name: "Intervaly 5×1 km".into(), steps: vec![wu, rep, cd] }
    }

    #[test]
    fn prevod_vystupu() {
        let text = "R2km, 5x1km (@5:40-5:35) s p-2min, V2km (cca 6:45+)";
        let w = to_workout(&sample(), text).unwrap();
        assert_eq!(w.lines(), ["rozklus 2 km", "5×", "  úsek 1 km @5:35–5:40", "  pauza 2 min", "výklus 2 km @6:45+"]);
        // tempo z textu, které model vynechal, převod zastaví
        let e = to_workout(&sample(), "R2km, 5x1km (@5:40-5:35) s p-2min, V2km (cca 6:45+), rovinky @4:50").unwrap_err();
        assert!(e.contains("4:50"), "{e}");
        let mut bad = sample();
        bad.steps[1].repeats = Some(0.0);
        assert!(to_workout(&bad, text).unwrap_err().contains("opakování"));
        let mut far = sample();
        far.steps[0].meters = Some(70000.0);
        assert!(to_workout(&far, text).is_err());
        let rev = AiOut { status: "NEEDS_REVIEW".into(), reason: "dvě varianty".into(), name: String::new(), steps: vec![] };
        assert_eq!(to_workout(&rev, text).unwrap_err(), "AI: dvě varianty");
    }

    #[test]
    fn schema_a_odpoved() {
        let sch = schema();
        let item = &sch["properties"]["steps"]["items"];
        assert_eq!(item["required"].as_array().unwrap().len(), item["properties"].as_object().unwrap().len(), "strict chce všechny položky povinné");
        assert!(!item["properties"]["steps"]["items"]["properties"]["kind"]["enum"].as_array().unwrap().iter().any(|k| k == "repeat"), "opakování v opakování ne");
        let body = request_body("gpt-test", "Volný běh");
        assert_eq!(body["messages"][1]["content"], "Volný běh", "do modelu jde jen text plánu");
        let content = r#"{"status":"OK","reason":"","name":"Běh","steps":[{"kind":"other","end":"time","meters":null,"seconds":1800,"paceFast":null,"paceSlow":null,"paceApprox":null,"note":"Z2","repeats":null,"steps":null}]}"#;
        let v = json!({"choices": [{"message": {"content": content, "refusal": null}}]});
        let out = parse_response(&v).unwrap();
        assert_eq!(to_workout(&out, "Volný běh 30 min").unwrap().steps[0].seconds, Some(1800.0));
        let refused = json!({"choices": [{"message": {"content": null, "refusal": "ne"}}]});
        assert!(parse_response(&refused).is_err());
        assert!(pace("5:5").is_err() && pace("1:00").is_err() && pace("5:30").unwrap() == 330);
        assert!(matches!(status_error(401, "m"), CallError { transient: false, .. }));
        assert!(status_error(429, "m").transient);
    }
}
