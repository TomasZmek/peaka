//! Modul `plan-ai` (#30): převod běhů z plánu, které lokální parser (`plan-parser`) nepřevedl,
//! přes OpenAI s vynuceným JSON schématem. Náhrada převodu, který dělalo GPT-4o v n8n.
//!
//! Bez klíče nic nedělá. Klíč k OpenAI si zadá uživatel ve webu (`/app/m/plan-ai`); Peaka ho
//! ověří a uloží k uživateli mezi osobní tajné hodnoty (`peaka_core::secrets`, soubor
//! `auth/secrets.json` v datovém volume). Z prostředí ani z nastavení modulu se klíč nebere.
//! Do modelu jde jen text plánu. Výsledek se zapíše do `workouts` se zdrojem `plan-ai`;
//! kalendář i odeslání do hodinek ho vezmou místo záznamu „ke kontrole“ od parseru.
//!
//! Převod na pozadí používá klíč prvního uživatele daného sportovce, který ho zadal (#185).
pub mod openai;

use anyhow::Result;
use axum::{
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post, put},
    Json, Router,
};
use chrono::{Duration, Local};
use polars::prelude::*;
use peaka_core::{
    audit::audit,
    auth,
    jobs::{self, BoxFuture, Event, JobOutcome, JobSpec, RunResult},
    module::{Capability, ConfigField, Manifest, Module},
    runtime::Runtime,
    schema::{record_id, DEFAULT_ATHLETE, PLAN_ENTRIES, WORKOUTS},
    secrets::SecretInfo,
    web::col_str,
    workout::{Step, Workout},
};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, sync::Arc};

pub const ID: &str = "plan-ai";
/// Název osobní tajné hodnoty s klíčem k OpenAI (sdílený s AI rozborem, #307).
pub const SECRET: &str = peaka_core::secrets::OPENAI_KEY;
/// Verze promptu a kontroly: při změně se tréninky převedou znovu.
pub const VERSION: &str = "1";
/// Parser i AI převádějí týden zpátky a dál.
const BACK_DAYS: i64 = 7;
/// Nejvýš tolik volání modelu za jeden běh (strop útraty).
const MAX_CALLS: usize = 20;
const DEFAULT_MODEL: &str = "gpt-4o";

static MANIFEST: Manifest = Manifest {
    id: ID,
    name: peaka_core::tr!("Převod plánu přes AI"),
    description: peaka_core::tr!("Běhy, které lokální převod nezvládne, převede přes OpenAI. Funguje až po zadání vlastního klíče k OpenAI ve webu; do modelu jde jen text plánu."),
    version: 1,
    capabilities: &[Capability::PlanTransformer],
    config: &[ConfigField { key: "model", label: peaka_core::tr!("Model OpenAI"), env: "OPENAI_MODEL", secret: false, required: false, default: Some(DEFAULT_MODEL) }],
    permissions: &["plan-ai:read", "plan-ai:write"],
    nav: &[peaka_core::module::NavEntry { label: peaka_core::tr!("AI převod"), path: "", place: peaka_core::module::NavPlace::Page("/kalendar"), icon: "sparkles" }],
    default_enabled: true,
};

/// `base` = adresa API OpenAI (v testech falešný server). Z webu ani env se nemění, aby klíč
/// nešel přesměrovat jinam.
pub struct PlanAi {
    base: String,
}

impl Default for PlanAi {
    fn default() -> Self {
        PlanAi { base: openai::DEFAULT_BASE.into() }
    }
}

impl PlanAi {
    pub fn with_base(base: &str) -> Self {
        PlanAi { base: base.into() }
    }
}

fn model(rt: &Runtime) -> String {
    rt.config(ID).get("model").unwrap_or(DEFAULT_MODEL).to_string()
}

/// Otisk textu, modelu a verze (FNV-1a): stejný text se znovu neposílá.
pub fn plan_hash(model: &str, text: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in format!("ai{VERSION}|{model}|{text}").bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

/// Výsledek jednoho běhu převodu.
#[derive(Debug, Default, PartialEq)]
pub struct Stats {
    pub ok: usize,
    pub review: usize,
    pub cached: usize,
    pub failed: usize,
    pub error: Option<String>,
}

struct Row {
    plan: String,
    date: String,
    name: String,
    steps: String,
    status: String,
    reason: String,
    hash: String,
}

/// Převede položky, které parser označil ke kontrole, a nahradí tréninky modulu od `from` dál.
pub async fn convert(rt: &Runtime, base: &str, key: &str, from: &str) -> Result<Stats> {
    let mut st = Stats::default();
    let Some(wdf) = rt.store.read(&WORKOUTS)? else { return Ok(st) };
    let texts: HashMap<String, String> = match rt.store.read(&PLAN_ENTRIES)? {
        Some(p) => col_str(&p, "id").into_iter().zip(col_str(&p, "text")).collect(),
        None => HashMap::new(),
    };
    let (src, plan, date, status, name, steps, reason, hash) = (
        col_str(&wdf, "source"),
        col_str(&wdf, "plan_entry_id"),
        col_str(&wdf, "date"),
        col_str(&wdf, "status"),
        col_str(&wdf, "name"),
        col_str(&wdf, "steps_json"),
        col_str(&wdf, "reason"),
        col_str(&wdf, "plan_hash"),
    );
    // dřívější výsledky AI podle položky plánu
    let mut prev: HashMap<&str, usize> = HashMap::new();
    for i in 0..wdf.height() {
        if src[i] == ID {
            prev.insert(plan[i].as_str(), i);
        }
    }
    let model = model(rt);
    let http = openai::client();
    let mut rows = vec![];
    let mut calls = 0;
    for i in 0..wdf.height() {
        if src[i] != "plan-parser" || status[i] != "review" || date[i].as_str() < from {
            continue;
        }
        let Some(text) = texts.get(&plan[i]).filter(|t| !t.trim().is_empty()) else { continue };
        let h = plan_hash(&model, text);
        let old = prev.get(plan[i].as_str()).copied();
        let keep = |j: usize| Row {
            plan: plan[j].clone(),
            date: date[i].clone(),
            name: name[j].clone(),
            steps: steps[j].clone(),
            status: status[j].clone(),
            reason: reason[j].clone(),
            hash: hash[j].clone(),
        };
        if let Some(j) = old.filter(|&j| hash[j] == h) {
            st.cached += 1;
            rows.push(keep(j));
            continue;
        }
        if calls >= MAX_CALLS || st.error.is_some() {
            if let Some(j) = old {
                rows.push(keep(j));
            }
            continue;
        }
        calls += 1;
        match openai::convert(&http, base, key, &model, text).await {
            Ok(out) => {
                let (nm, js, stt, rs) = match openai::to_workout(&out, text) {
                    Ok(w) => {
                        st.ok += 1;
                        (w.name, serde_json::to_string(&w.steps)?, "ok", String::new())
                    }
                    Err(e) => {
                        st.review += 1;
                        (String::new(), "[]".into(), "review", e)
                    }
                };
                rows.push(Row { plan: plan[i].clone(), date: date[i].clone(), name: nm, steps: js, status: stt.into(), reason: rs, hash: h });
            }
            Err(e) => {
                st.failed += 1;
                if let Some(j) = old {
                    rows.push(keep(j));
                }
                // klíč nebo model nefunguje: další volání nemají smysl
                if !e.transient || st.failed >= 3 {
                    st.error = Some(e.message);
                }
            }
        }
    }
    let n = rows.len();
    let df = df!(
        "id" => rows.iter().map(|r| record_id(ID, &r.plan)).collect::<Vec<_>>(),
        "athlete_id" => vec![DEFAULT_ATHLETE; n],
        "source" => vec![ID; n],
        "plan_entry_id" => rows.iter().map(|r| r.plan.clone()).collect::<Vec<_>>(),
        "name" => rows.iter().map(|r| r.name.clone()).collect::<Vec<_>>(),
        "steps_json" => rows.iter().map(|r| r.steps.clone()).collect::<Vec<_>>(),
        "date" => rows.iter().map(|r| r.date.clone()).collect::<Vec<_>>(),
        "status" => rows.iter().map(|r| r.status.clone()).collect::<Vec<_>>(),
        "reason" => rows.iter().map(|r| r.reason.clone()).collect::<Vec<_>>(),
        "plan_hash" => rows.iter().map(|r| r.hash.clone()).collect::<Vec<_>>()
    )?;
    rt.store.replace(&WORKOUTS, col("source").eq(lit(ID)).and(col("date").gt_eq(lit(from.to_string()))), df)?;
    Ok(st)
}

/// Klíč pro běh na pozadí: první uživatel tohoto sportovce, který ho zadal.
fn job_key(rt: &Runtime) -> Result<Option<String>> {
    for u in rt.secret_owners(SECRET)? {
        if let Some(k) = rt.secrets.get(&u, SECRET)? {
            return Ok(Some(k));
        }
    }
    Ok(None)
}

async fn job(rt: Arc<Runtime>, base: String) -> Result<JobOutcome> {
    let Some(key) = job_key(&rt)? else {
        return Ok(JobOutcome { records: 0, message: peaka_core::tr!("klíč k OpenAI není zadaný, AI převod nic nedělá").into() });
    };
    let from = (Local::now().date_naive() - Duration::days(BACK_DAYS)).to_string();
    let st = convert(&rt, &base, &key, &from).await?;
    if let Some(e) = st.error {
        anyhow::bail!(peaka_core::trf!("{e} (převedeno {ok}, ke kontrole {review})", ok = st.ok, review = st.review));
    }
    Ok(JobOutcome {
        records: (st.ok + st.review) as i64,
        message: peaka_core::trf!("AI převedla {ok}, ke kontrole {review}, beze změny {cached}, chyby {failed}", ok = st.ok, review = st.review, cached = st.cached, failed = st.failed),
    })
}

// ---------- web ----------

#[derive(Serialize)]
struct Item {
    date: String,
    text: String,
    status: String,
    name: String,
    reason: String,
    /// důvod lokálního parseru, proč to nepřevedl
    parser_reason: String,
    lines: Vec<String>,
}

#[derive(Serialize)]
struct Data {
    key: Option<SecretInfo>,
    /// klíč zadal někdo jiný (převod na pozadí tedy běží)
    other_key: bool,
    model: String,
    /// položky čekající na převod (parser je nepřevedl a AI ještě ne)
    waiting: usize,
    items: Vec<Item>,
    can_write: bool,
}

fn err(code: StatusCode, msg: impl Into<String>) -> Response {
    (code, msg.into()).into_response()
}

fn user() -> Result<String, Response> {
    let u = auth::current().ok_or_else(|| err(StatusCode::UNAUTHORIZED, peaka_core::tr!("nepřihlášeno")))?;
    if u.token.is_some() {
        return Err(err(StatusCode::FORBIDDEN, peaka_core::tr!("klíč k AI se spravuje jen z přihlášeného prohlížeče, ne API tokenem")));
    }
    Ok(u.name)
}

fn build(rt: &Runtime, name: Option<&str>) -> Result<Data> {
    let key = match name {
        Some(n) => rt.secrets.info(n, SECRET)?,
        None => None,
    };
    let other_key = rt.secret_owners(SECRET)?.iter().any(|u| Some(u.as_str()) != name);
    let from = (Local::now().date_naive() - Duration::days(BACK_DAYS)).to_string();
    let mut items = vec![];
    let mut waiting = 0;
    if let Some(wdf) = rt.store.read(&WORKOUTS)? {
        let texts: HashMap<String, String> = match rt.store.read(&PLAN_ENTRIES)? {
            Some(p) => col_str(&p, "id").into_iter().zip(col_str(&p, "text")).collect(),
            None => HashMap::new(),
        };
        let (src, plan, date, status, nm, steps, reason) = (
            col_str(&wdf, "source"),
            col_str(&wdf, "plan_entry_id"),
            col_str(&wdf, "date"),
            col_str(&wdf, "status"),
            col_str(&wdf, "name"),
            col_str(&wdf, "steps_json"),
            col_str(&wdf, "reason"),
        );
        let ai: HashMap<&str, usize> = (0..wdf.height()).filter(|&i| src[i] == ID).map(|i| (plan[i].as_str(), i)).collect();
        for i in 0..wdf.height() {
            if src[i] != "plan-parser" || status[i] != "review" || date[i] < from {
                continue;
            }
            let text = texts.get(&plan[i]).cloned().unwrap_or_default();
            match ai.get(plan[i].as_str()) {
                Some(&j) => {
                    let lines = serde_json::from_str::<Vec<Step>>(&steps[j])
                        .ok()
                        .filter(|_| status[j] == "ok")
                        .map(|s| Workout { name: nm[j].clone(), steps: s }.lines())
                        .unwrap_or_default();
                    items.push(Item {
                        date: date[i].clone(),
                        text,
                        status: status[j].clone(),
                        name: nm[j].clone(),
                        reason: reason[j].clone(),
                        parser_reason: reason[i].clone(),
                        lines,
                    });
                }
                None => {
                    waiting += 1;
                    items.push(Item {
                        date: date[i].clone(),
                        text,
                        status: "waiting".into(),
                        name: String::new(),
                        reason: String::new(),
                        parser_reason: reason[i].clone(),
                        lines: vec![],
                    });
                }
            }
        }
    }
    items.sort_by(|a, b| a.date.cmp(&b.date));
    Ok(Data { key, other_key, model: model(rt), waiting, items, can_write: auth::may("plan-ai:write") })
}

async fn data(State(st): State<Web>) -> Response {
    let name = auth::current().map(|u| u.name);
    match build(&st.rt, name.as_deref()) {
        Ok(d) => Json(d).into_response(),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")),
    }
}

#[derive(Deserialize)]
struct KeyIn {
    key: String,
}

/// Rozumný tvar klíče, než se pošle k ověření (klíče OpenAI začínají `sk-`).
fn plausible(key: &str) -> bool {
    key.starts_with("sk-") && (20..=300).contains(&key.len()) && key.chars().all(|c| c.is_ascii_graphic())
}

async fn key_put(State(st): State<Web>, Json(inp): Json<KeyIn>) -> Response {
    let name = match user() {
        Ok(n) => n,
        Err(r) => return r,
    };
    let key = inp.key.trim();
    if !plausible(key) {
        return err(StatusCode::BAD_REQUEST, peaka_core::tr!("tohle nevypadá jako klíč OpenAI (začíná „sk-“)"));
    }
    let model = model(&st.rt);
    if let Err(e) = openai::verify(&openai::client(), &st.base, key, &model).await {
        return err(StatusCode::BAD_REQUEST, peaka_core::trf!("klíč se nepodařilo ověřit: {e}"));
    }
    if let Err(e) = st.rt.secrets.set(&name, SECRET, key) {
        return err(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}"));
    }
    audit("ai-klic-ulozen", ID);
    let rt = st.rt.clone();
    tokio::spawn(async move {
        jobs::run_job(&rt, ID, "prevod").await;
    });
    data(State(st)).await
}

async fn key_delete(State(st): State<Web>) -> Response {
    let name = match user() {
        Ok(n) => n,
        Err(r) => return r,
    };
    match st.rt.secrets.remove(&name, SECRET) {
        Ok(_) => {
            audit("ai-klic-smazan", ID);
            data(State(st)).await
        }
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")),
    }
}

async fn run_now(State(st): State<Web>) -> Response {
    match jobs::run_job(&st.rt, ID, "prevod").await {
        RunResult::Ok(o) => Json(serde_json::json!({ "message": o.message })).into_response(),
        RunResult::Failed(e) => err(StatusCode::BAD_GATEWAY, e),
        RunResult::Skipped => err(StatusCode::CONFLICT, peaka_core::tr!("převod už běží nebo je modul vypnutý")),
    }
}

#[derive(Clone)]
struct Web {
    rt: Arc<Runtime>,
    base: String,
}

impl Module for PlanAi {
    fn manifest(&self) -> &'static Manifest {
        &MANIFEST
    }

    fn router(&self, rt: Arc<Runtime>) -> Option<Router> {
        Some(
            Router::new()
                .route("/data", get(data))
                .route("/klic", put(key_put).delete(key_delete))
                .route("/prevest", post(run_now))
                .with_state(Web { rt, base: self.base.clone() }),
        )
    }

    fn jobs(&self) -> Vec<JobSpec> {
        let base = self.base.clone();
        vec![JobSpec::new("prevod", peaka_core::tr!("Převod plánu přes AI"), std::time::Duration::from_secs(3600), move |rt| job(rt, base.clone()))]
    }

    fn on_event(&self, rt: &Arc<Runtime>, event: &Event) -> BoxFuture<()> {
        let after_parser = matches!(event, Event::WorkoutsConverted { source } if source == "plan-parser");
        let rt = rt.clone();
        Box::pin(async move {
            if after_parser {
                jobs::run_job(&rt, ID, "prevod").await;
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::post;
    use peaka_core::store::Store;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static CALLS: AtomicUsize = AtomicUsize::new(0);

    /// Falešné OpenAI: klíč `sk-test-…` platí, „Var 1“ vrátí ke kontrole, jinak volný běh 30 min.
    async fn fake() -> String {
        async fn models(headers: axum::http::HeaderMap) -> StatusCode {
            let ok = headers.get("authorization").and_then(|v| v.to_str().ok()).is_some_and(|v| v.starts_with("Bearer sk-test-"));
            if ok { StatusCode::OK } else { StatusCode::UNAUTHORIZED }
        }
        async fn chat(Json(body): Json<serde_json::Value>) -> Json<serde_json::Value> {
            CALLS.fetch_add(1, Ordering::SeqCst);
            assert_eq!(body["response_format"]["json_schema"]["strict"], true);
            let text = body["messages"][1]["content"].as_str().unwrap_or_default();
            let content = if text.contains("Var 1") {
                r#"{"status":"NEEDS_REVIEW","reason":"dvě varianty","name":"","steps":[]}"#
            } else {
                r#"{"status":"OK","reason":"","name":"Lehký běh","steps":[{"kind":"other","end":"time","meters":null,"seconds":1800,"paceFast":null,"paceSlow":null,"paceApprox":null,"note":"Z2","repeats":null,"steps":null}]}"#
            };
            Json(serde_json::json!({"choices": [{"message": {"content": content, "refusal": null}}]}))
        }
        let app = Router::new().route("/v1/models/{m}", get(models)).route("/v1/chat/completions", post(chat));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        format!("http://{addr}/v1")
    }

    #[tokio::test]
    async fn prevod_jen_s_klicem() {
        let dir = std::env::temp_dir().join(format!("peaka-plan-ai-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let base = fake().await;
        let rt = Runtime::with_env(Store::open(&dir).unwrap(), vec![Arc::new(PlanAi::with_base(&base))], Box::new(|_| None)).unwrap();
        let plan = df!(
            "id" => ["sheet:2030-01-01", "sheet:2030-01-02", "sheet:2030-01-03"],
            "athlete_id" => [1i64; 3], "source" => ["sheet"; 3],
            "external_id" => ["2030-01-01", "2030-01-02", "2030-01-03"],
            "date" => ["2030-01-01", "2030-01-02", "2030-01-03"],
            "text" => ["Lehce půl hodinky v Z2", "Var 1: běh / Var 2: kolo", "R2km, 6x1km (@5:45) s p-2min, V2km"],
            "status" => ["planned"; 3]
        )
        .unwrap();
        rt.store.upsert(&PLAN_ENTRIES, plan).unwrap();
        let wo = df!(
            "id" => ["plan-parser:a", "plan-parser:b", "plan-parser:c"], "athlete_id" => [DEFAULT_ATHLETE; 3], "source" => ["plan-parser"; 3],
            "plan_entry_id" => ["sheet:2030-01-01", "sheet:2030-01-02", "sheet:2030-01-03"], "name" => ["", "", "Intervaly"],
            "steps_json" => ["[]", "[]", "[]"], "date" => ["2030-01-01", "2030-01-02", "2030-01-03"],
            "status" => ["review", "review", "ok"], "reason" => ["nejde převést", "nejde převést", ""], "plan_hash" => ["h1", "h2", "h3"]
        )
        .unwrap();
        rt.store.upsert(&WORKOUTS, wo).unwrap();

        // bez klíče nic
        let o = job(rt.clone(), base.clone()).await.unwrap();
        assert!(o.message.contains("není zadaný"), "{}", o.message);
        assert_eq!(CALLS.load(Ordering::SeqCst), 0);

        // neplatný klíč se při ověření odmítne
        assert!(openai::verify(&openai::client(), &base, "sk-spatny-0000000000000", "gpt-4o").await.is_err());
        openai::verify(&openai::client(), &base, "sk-test-0000000000000000", "gpt-4o").await.unwrap();
        rt.secrets.set("e2e", SECRET, "sk-test-0000000000000000").unwrap();

        let st = convert(&rt, &base, &job_key(&rt).unwrap().unwrap(), "2029-12-25").await.unwrap();
        assert_eq!((st.ok, st.review, st.cached), (1, 1, 0), "převedená položka parseru se AI neposílá");
        assert_eq!(CALLS.load(Ordering::SeqCst), 2);
        let w = rt.store.read(&WORKOUTS).unwrap().unwrap();
        let ai: Vec<usize> = (0..w.height()).filter(|&i| col_str(&w, "source")[i] == ID).collect();
        assert_eq!(ai.len(), 2);
        let d = build(&rt, Some("e2e")).unwrap();
        assert_eq!(d.key.unwrap().tail, "…0000");
        assert_eq!(d.items.len(), 2);
        assert_eq!(d.items[0].lines, ["jiné 30 min (Z2)"]);
        assert_eq!(d.items[1].reason, "AI: dvě varianty");
        // kalendář vezme výsledek AI místo „ke kontrole“
        let chosen = peaka_core::workout::chosen_rows(&col_str(&w, "plan_entry_id"), &col_str(&w, "source"), &col_str(&w, "status"));
        assert!(chosen.iter().any(|&i| col_str(&w, "source")[i] == ID && col_str(&w, "status")[i] == "ok"));

        // stejný text se znovu neposílá
        let st = convert(&rt, &base, "sk-test-0000000000000000", "2029-12-25").await.unwrap();
        assert_eq!(st.cached, 2);
        assert_eq!(CALLS.load(Ordering::SeqCst), 2);
        assert_eq!(rt.store.read(&WORKOUTS).unwrap().unwrap().height(), 5);

        // jiný uživatel klíč nevidí
        assert!(build(&rt, Some("jiny")).unwrap().key.is_none());
        assert!(build(&rt, Some("jiny")).unwrap().other_key);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
