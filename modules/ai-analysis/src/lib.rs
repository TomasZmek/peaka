//! Modul `ai-analysis` (#249): týdenní rozbor „jak na tom jsem a co s tím“ od jazykového modelu.
//!
//! Opt-in: dokud si uživatel nezadá vlastní server modelu (OpenAI, nebo lokální Ollama na NASu,
//! kdy data neopustí domácí síť), nic se neposílá. Adresa, model a klíč se ukládají k uživateli
//! mezi osobní tajné hodnoty (`peaka_core::secrets`), nikdy z env ani z nastavení modulu.
//!
//! Do modelu jde jen souhrn ze [`summary`] (čísla, bez jména, polohy, názvů a poznámek); přesně
//! tentýž JSON jde zobrazit v náhledu. Výstup je nedůvěryhodný text ([`llm::check`]): uloží se do
//! tabulky `insights` a jen se zobrazí, nic se podle něj samo nemění.
pub mod activity;
pub mod label;
pub mod llm;
pub mod recipe;
pub mod summary;

use anyhow::Result;
use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use chrono::{Duration, Local, NaiveDate, Utc};
use peaka_core::{
    audit::audit,
    auth,
    jobs::{JobOutcome, JobSpec},
    module::{Capability, Card, Manifest, Module, NavEntry, NavPlace},
    runtime::Runtime,
    schema::INSIGHTS,
    web::col_str,
};
use polars::prelude::*;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub const ID: &str = "ai-analysis";
/// Osobní tajné hodnoty: nastavení (adresa, model, jazyk) a klíč.
pub const SECRET_CONF: &str = "ai_analysis_conf";
/// Klíč k jinému serveru než OpenAI (např. Ollama za proxy); pro OpenAI se bere osobní
/// klíč k OpenAI sdílený s převodem plánu (`secrets::OPENAI_KEY`, #307).
pub const SECRET_KEY: &str = "ai_analysis_key";
/// Zdroj v `insights` pro rozbory jednotlivých tréninků (#316); `id` = id aktivity.
pub const SOURCE_ACTIVITY: &str = "ai-analysis-aktivita";
/// Automatický rozbor nejvýš jednou za tolik dní.
const EVERY_DAYS: i64 = 7;
/// Kolik rozborů ukazovat v historii.
const HISTORY: usize = 12;

static MANIFEST: Manifest = Manifest {
    id: ID,
    name: peaka_core::tr!("AI rozbor tréninku"),
    description: peaka_core::tr!("Jednou týdně (nebo na tlačítko) pošle jazykovému modelu souhrn posledních týdnů a ukáže rozbor, rizika a doporučení k plánu. Funguje až po zadání vlastního serveru modelu (OpenAI, nebo lokální Ollama); do modelu jdou jen čísla, žádné jméno ani poloha."),
    version: 1,
    capabilities: &[Capability::View, Capability::LabelReader, Capability::DishDrafter],
    config: &[],
    permissions: &["ai-analysis:read", "ai-analysis:write"],
    nav: &[NavEntry { label: peaka_core::tr!("AI rozbor"), path: "", place: NavPlace::Analysis, icon: "sparkles" }],
    default_enabled: true,
};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Conf {
    pub base: String,
    pub model: String,
    /// jazyk rozboru (`cs`, `en`)
    pub lang: String,
}

/// Pod jakým názvem je klíč pro danou adresu: OpenAI sdílí osobní klíč k OpenAI.
fn key_name(base: &str) -> &'static str {
    if llm::needs_key(base) {
        peaka_core::secrets::OPENAI_KEY
    } else {
        SECRET_KEY
    }
}

/// Klíč uživatele pro adresu; u OpenAI záložně i klíč uložený dřív přímo v AI rozboru.
fn user_key(rt: &Runtime, user: &str, base: &str) -> Option<String> {
    let k = rt.secrets.get(user, key_name(base)).ok().flatten();
    if k.is_none() && llm::needs_key(base) {
        return rt.secrets.get(user, SECRET_KEY).ok().flatten();
    }
    k
}

fn key_tail(rt: &Runtime, user: &str, name: &str) -> String {
    rt.secrets.info(user, name).ok().flatten().map(|i| i.tail).unwrap_or_default()
}

fn conf_of(rt: &Runtime, user: &str) -> Result<Option<Conf>> {
    Ok(rt.secrets.get(user, SECRET_CONF)?.and_then(|s| serde_json::from_str(&s).ok()))
}

/// Nastavení pro běh na pozadí: první uživatel tohoto sportovce, který ho zadal.
fn job_conf(rt: &Runtime) -> Result<Option<(Conf, Option<String>)>> {
    for u in rt.secret_owners(SECRET_CONF)? {
        if let Some(c) = conf_of(rt, &u)? {
            let key = user_key(rt, &u, &c.base);
            return Ok(Some((c, key)));
        }
    }
    Ok(None)
}

/// Uložený rozbor.
#[derive(Serialize, Debug)]
pub struct Insight {
    pub id: String,
    pub date: String,
    pub created_at: String,
    pub model: String,
    pub analysis: llm::Analysis,
    /// co přesně odešlo do modelu (jen v detailu)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input: Option<serde_json::Value>,
}

fn insights(rt: &Runtime, with_input: bool) -> Result<Vec<Insight>> {
    let Some(df) = rt.store.read(&INSIGHTS)? else { return Ok(vec![]) };
    let (src, id, date, created, model, input, output) =
        (col_str(&df, "source"), col_str(&df, "id"), col_str(&df, "date"), col_str(&df, "created_at"), col_str(&df, "model"), col_str(&df, "input_json"), col_str(&df, "output_json"));
    let mut out: Vec<Insight> = (0..df.height())
        .filter(|&i| src[i] == ID)
        .filter_map(|i| {
            Some(Insight {
                id: id[i].clone(),
                date: date[i].clone(),
                created_at: created[i].clone(),
                model: model[i].clone(),
                analysis: serde_json::from_str(&output[i]).ok()?,
                input: if with_input { serde_json::from_str(&input[i]).ok() } else { None },
            })
        })
        .collect();
    out.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    Ok(out)
}

/// Spočítá souhrn, zavolá model a uloží rozbor (jeden na den, nový přepíše starší téhož dne).
pub async fn run(rt: &Runtime, conf: &Conf, key: Option<&str>, today: NaiveDate) -> Result<Insight, llm::CallError> {
    let fail = |e: anyhow::Error| llm::CallError { message: format!("{e:#}"), transient: false };
    let s = summary::build(rt, today).map_err(fail)?;
    let input = serde_json::to_value(&s).map_err(|e| fail(e.into()))?;
    let a = llm::analyze(&llm::client(), &conf.base, key, &conf.model, &conf.lang, &input, today).await?;
    let ins = Insight { id: today.to_string(), date: today.to_string(), created_at: Utc::now().to_rfc3339(), model: conf.model.clone(), analysis: a, input: Some(input) };
    let df = df!(
        "id" => [ins.id.as_str()],
        "athlete_id" => [rt.athlete()],
        "source" => [ID],
        "date" => [ins.date.as_str()],
        "created_at" => [ins.created_at.as_str()],
        "model" => [ins.model.as_str()],
        "input_json" => [ins.input.as_ref().map(|v| v.to_string()).unwrap_or_default()],
        "output_json" => [serde_json::to_string(&ins.analysis).unwrap_or_default()]
    )
    .map_err(|e| fail(e.into()))?;
    rt.store.upsert(&INSIGHTS, df).map_err(fail)?;
    Ok(ins)
}

/// Uložený rozbor jednoho tréninku (#316).
#[derive(Serialize, Debug)]
pub struct ActInsight {
    pub activity_id: String,
    pub created_at: String,
    pub model: String,
    pub analysis: llm::ActAnalysis,
    /// co přesně odešlo do modelu (jen na vyžádání)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input: Option<serde_json::Value>,
}

fn act_insight(rt: &Runtime, activity_id: &str, with_input: bool) -> Result<Option<ActInsight>> {
    let Some(df) = rt.store.read(&INSIGHTS)? else { return Ok(None) };
    let (src, id, created, model, input, output) = (col_str(&df, "source"), col_str(&df, "id"), col_str(&df, "created_at"), col_str(&df, "model"), col_str(&df, "input_json"), col_str(&df, "output_json"));
    Ok((0..df.height()).find(|&i| src[i] == SOURCE_ACTIVITY && id[i] == activity_id).and_then(|i| {
        Some(ActInsight {
            activity_id: id[i].clone(),
            created_at: created[i].clone(),
            model: model[i].clone(),
            analysis: serde_json::from_str(&output[i]).ok()?,
            input: if with_input { serde_json::from_str(&input[i]).ok() } else { None },
        })
    }))
}

/// Rozbor jednoho tréninku: souhrn proti podobným, model, uložení (nový přepíše starší).
pub async fn run_activity(rt: &Runtime, conf: &Conf, key: Option<&str>, activity_id: &str) -> Result<ActInsight, llm::CallError> {
    let fail = |e: anyhow::Error| llm::CallError { message: format!("{e:#}"), transient: false };
    let Some(s) = activity::build(rt, activity_id).map_err(fail)? else {
        return Err(llm::CallError { message: peaka_core::tr!("aktivita nenalezena").into(), transient: false });
    };
    let input = serde_json::to_value(&s).map_err(|e| fail(e.into()))?;
    let a = llm::analyze_activity(&llm::client(), &conf.base, key, &conf.model, &conf.lang, &input).await?;
    let ins = ActInsight { activity_id: activity_id.to_string(), created_at: Utc::now().to_rfc3339(), model: conf.model.clone(), analysis: a, input: Some(input) };
    let df = df!(
        "id" => [activity_id],
        "athlete_id" => [rt.athlete()],
        "source" => [SOURCE_ACTIVITY],
        "date" => [s.activity.date.as_str()],
        "created_at" => [ins.created_at.as_str()],
        "model" => [ins.model.as_str()],
        "input_json" => [ins.input.as_ref().map(|v| v.to_string()).unwrap_or_default()],
        "output_json" => [serde_json::to_string(&ins.analysis).unwrap_or_default()]
    )
    .map_err(|e| fail(e.into()))?;
    rt.store.upsert(&INSIGHTS, df).map_err(fail)?;
    Ok(ins)
}

/// Job: rozbor, pokud je nastavený server a poslední rozbor je starší než týden.
async fn job(rt: Arc<Runtime>) -> Result<JobOutcome> {
    let Some((conf, key)) = job_conf(&rt)? else {
        return Ok(JobOutcome { records: 0, message: peaka_core::tr!("server modelu není nastavený, AI rozbor nic nedělá").into() });
    };
    let today = Local::now().date_naive();
    if let Some(last) = insights(&rt, false)?.first() {
        if NaiveDate::parse_from_str(&last.date, "%Y-%m-%d").is_ok_and(|d| today - d < Duration::days(EVERY_DAYS)) {
            return Ok(JobOutcome { records: 0, message: peaka_core::trf!("poslední rozbor je z {datum}, další za týden", datum = last.date.clone()) });
        }
    }
    match run(&rt, &conf, key.as_deref(), today).await {
        Ok(_) => Ok(JobOutcome { records: 1, message: peaka_core::trf!("rozbor uložen (model {model})", model = conf.model) }),
        Err(e) => anyhow::bail!(e.message),
    }
}

// ---------- web ----------

fn err(code: StatusCode, msg: impl Into<String>) -> Response {
    (code, msg.into()).into_response()
}

fn user() -> Result<auth::CurrentUser, Response> {
    let u = auth::current().ok_or_else(|| err(StatusCode::UNAUTHORIZED, peaka_core::tr!("nepřihlášeno")))?;
    if u.token.is_some() {
        return Err(err(StatusCode::FORBIDDEN, peaka_core::tr!("server modelu se nastavuje jen z přihlášeného prohlížeče, ne API tokenem")));
    }
    Ok(u)
}

#[derive(Serialize)]
struct ConfView {
    base: String,
    model: String,
    lang: String,
    /// konec uloženého klíče, prázdné = bez klíče
    key_tail: String,
    /// data odcházejí mimo domácí síť (veřejná služba)
    external: bool,
}

#[derive(Serialize)]
struct Data {
    conf: Option<ConfView>,
    /// server nastavil někdo jiný (rozbor na pozadí tedy běží)
    other_conf: bool,
    /// konec osobního klíče k OpenAI (sdílený s převodem plánu); prázdné = žádný
    openai_key_tail: String,
    latest: Option<Insight>,
    history: Vec<HistoryItem>,
    can_write: bool,
}

#[derive(Serialize)]
struct HistoryItem {
    id: String,
    date: String,
    status: String,
    headline: String,
}

/// Leží adresa mimo domácí síť? (veřejná jména a adresy; `localhost`, `.local`, privátní IP ne)
fn external(base: &str) -> bool {
    let Some(host) = reqwest::Url::parse(base).ok().and_then(|u| u.host_str().map(|h| h.trim_matches(['[', ']']).to_string())) else { return true };
    if host == "localhost" || host.ends_with(".local") || host.ends_with(".lan") || host.ends_with(".home.arpa") || !host.contains('.') && !host.contains(':') {
        return false;
    }
    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(ip)) => !(ip.is_private() || ip.is_loopback() || ip.is_link_local()),
        Ok(std::net::IpAddr::V6(ip)) => !(ip.is_loopback() || (ip.segments()[0] & 0xfe00) == 0xfc00),
        Err(_) => true,
    }
}

fn build(rt: &Runtime, name: Option<&str>) -> Result<Data> {
    let conf = match name {
        Some(n) => conf_of(rt, n)?.map(|c| {
            let key_tail = user_key(rt, n, &c.base).map(|k| peaka_core::secrets::tail(&k)).unwrap_or_default();
            ConfView { external: external(&c.base), base: c.base, model: c.model, lang: c.lang, key_tail }
        }),
        None => None,
    };
    let other_conf = rt.secret_owners(SECRET_CONF)?.iter().any(|u| Some(u.as_str()) != name);
    let mut all = insights(rt, false)?;
    let history = all.iter().take(HISTORY).map(|i| HistoryItem { id: i.id.clone(), date: i.date.clone(), status: i.analysis.status.clone(), headline: i.analysis.headline.clone() }).collect();
    let latest = (!all.is_empty()).then(|| all.remove(0));
    let openai_key_tail = name.map(|n| key_tail(rt, n, peaka_core::secrets::OPENAI_KEY)).unwrap_or_default();
    Ok(Data { conf, other_conf, openai_key_tail, latest, history, can_write: auth::may("ai-analysis:write") })
}

async fn data(State(st): State<Web>) -> Response {
    let name = auth::current().map(|u| u.name);
    match build(&st.rt, name.as_deref()) {
        Ok(d) => Json(d).into_response(),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")),
    }
}

/// Detail rozboru včetně toho, co odešlo do modelu.
async fn detail(State(st): State<Web>, Path(id): Path<String>) -> Response {
    match insights(&st.rt, true) {
        Ok(all) => match all.into_iter().find(|i| i.id == id) {
            Some(i) => Json(i).into_response(),
            None => err(StatusCode::NOT_FOUND, peaka_core::tr!("rozbor nenalezen")),
        },
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")),
    }
}

/// Náhled: co přesně by teď odešlo do modelu.
async fn preview(State(st): State<Web>) -> Response {
    match summary::build(&st.rt, Local::now().date_naive()) {
        Ok(s) => Json(s).into_response(),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")),
    }
}

#[derive(Deserialize)]
struct ConfIn {
    base: String,
    model: String,
    /// nový klíč; chybí = ponechat uložený (při stejné adrese), prázdný = bez klíče
    key: Option<String>,
}

async fn conf_put(State(st): State<Web>, Json(inp): Json<ConfIn>) -> Response {
    let u = match user() {
        Ok(u) => u,
        Err(r) => return r,
    };
    let Some(base) = llm::normalize_base(&inp.base) else {
        return err(StatusCode::BAD_REQUEST, peaka_core::tr!("adresa API musí být http(s)://…, např. https://api.openai.com/v1 nebo http://nas:11434/v1"));
    };
    let model = inp.model.trim().to_string();
    if model.is_empty() || model.len() > 100 || !model.chars().all(|c| c.is_ascii_graphic()) {
        return err(StatusCode::BAD_REQUEST, peaka_core::tr!("zadej název modelu, např. gpt-4.1-mini nebo llama3.1:8b"));
    }
    let old = conf_of(&st.rt, &u.name).ok().flatten();
    let key = match inp.key.as_deref().map(str::trim) {
        Some(k) => Some(k.to_string()).filter(|k| !k.is_empty()),
        // klíč se nikdy nepošle na jinou adresu, než pro kterou byl zadaný
        // OpenAI: uložený osobní klíč k OpenAI (i z převodu plánu, #307)
        None if llm::needs_key(&base) => user_key(&st.rt, &u.name, &base),
        None if old.as_ref().is_some_and(|o| o.base == base) => st.rt.secrets.get(&u.name, SECRET_KEY).ok().flatten(),
        None => None,
    };
    if key.as_ref().is_some_and(|k| k.len() > 300 || !k.chars().all(|c| c.is_ascii_graphic())) {
        return err(StatusCode::BAD_REQUEST, peaka_core::tr!("klíč má neplatný tvar"));
    }
    if llm::needs_key(&base) && key.is_none() {
        return err(StatusCode::BAD_REQUEST, peaka_core::tr!("OpenAI potřebuje klíč (začíná „sk-“)"));
    }
    if let Err(e) = llm::verify(&llm::client(), &base, key.as_deref(), &model).await {
        return err(StatusCode::BAD_REQUEST, peaka_core::trf!("server modelu se nepodařilo ověřit: {e}"));
    }
    let conf = Conf { base, model, lang: u.lang.clone().unwrap_or_else(|| "cs".into()) };
    let saved = st.rt.secrets.set(&u.name, SECRET_CONF, &serde_json::to_string(&conf).unwrap_or_default()).and_then(|_| match &key {
        Some(k) => st.rt.secrets.set(&u.name, key_name(&conf.base), k).and_then(|_| {
            // klíč k OpenAI je teď osobní a sdílený; starou kopii v AI rozboru netřeba držet
            if llm::needs_key(&conf.base) {
                st.rt.secrets.remove(&u.name, SECRET_KEY).map(|_| ())
            } else {
                Ok(())
            }
        }),
        None => st.rt.secrets.remove(&u.name, SECRET_KEY).map(|_| ()),
    });
    if let Err(e) = saved {
        return err(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}"));
    }
    audit("ai-rozbor-nastaven", ID);
    data(State(st)).await
}

async fn conf_delete(State(st): State<Web>) -> Response {
    let u = match user() {
        Ok(u) => u,
        Err(r) => return r,
    };
    let r = st.rt.secrets.remove(&u.name, SECRET_CONF).and_then(|_| st.rt.secrets.remove(&u.name, SECRET_KEY));
    match r {
        Ok(_) => {
            audit("ai-rozbor-vypnut", ID);
            data(State(st)).await
        }
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")),
    }
}

/// Tlačítko „Analyzovat teď“: rozbor hned, s nastavením přihlášeného uživatele (nebo toho, kdo
/// server nastavil). Mimo plánovač, aby se při startu sám nespustil.
/// Nastavení pro ruční rozbor: přihlášeného uživatele, jinak toho, kdo server nastavil.
fn request_conf(rt: &Runtime) -> Option<(Conf, Option<String>)> {
    let name = auth::current().map(|u| u.name);
    let mine = name.as_deref().and_then(|n| conf_of(rt, n).ok().flatten().map(|c| {
        let key = user_key(rt, n, &c.base);
        (c, key)
    }));
    mine.or_else(|| job_conf(rt).ok().flatten())
}

async fn run_now(State(st): State<Web>) -> Response {
    let Some((conf, key)) = request_conf(&st.rt) else {
        return err(StatusCode::CONFLICT, peaka_core::tr!("server modelu není nastavený, AI rozbor nic nedělá"));
    };
    let Ok(_guard) = st.busy.try_lock() else {
        return err(StatusCode::CONFLICT, peaka_core::tr!("rozbor už běží"));
    };
    match run(&st.rt, &conf, key.as_deref(), Local::now().date_naive()).await {
        Ok(_) => {
            audit("ai-rozbor-spusten", ID);
            data(State(st.clone())).await
        }
        Err(e) => err(StatusCode::BAD_GATEWAY, e.message),
    }
}

/// Data sekce „AI rozbor tréninku“ v detailu aktivity (i `modules.ai-analysis` v detailu aktivity).
#[derive(Serialize)]
struct ActView {
    /// server modelu je nastavený (rozbor jde vytvořit)
    configured: bool,
    can_write: bool,
    analysis: Option<ActInsight>,
}

fn act_view(rt: &Runtime, activity_id: &str, with_input: bool) -> Result<ActView> {
    Ok(ActView { configured: request_conf(rt).is_some(), can_write: auth::may("ai-analysis:write"), analysis: act_insight(rt, activity_id, with_input)? })
}

/// Uložený rozbor tréninku včetně toho, co odešlo do modelu.
async fn activity_get(State(st): State<Web>, Path(id): Path<String>) -> Response {
    match act_view(&st.rt, &id, true) {
        Ok(v) => Json(v).into_response(),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")),
    }
}

/// Tlačítko „AI rozbor tréninku“ (a „Znovu“).
async fn activity_run(State(st): State<Web>, Path(id): Path<String>) -> Response {
    let Some((conf, key)) = request_conf(&st.rt) else {
        return err(StatusCode::CONFLICT, peaka_core::tr!("server modelu není nastavený, AI rozbor nic nedělá"));
    };
    let Ok(_guard) = st.busy.try_lock() else {
        return err(StatusCode::CONFLICT, peaka_core::tr!("rozbor už běží"));
    };
    match run_activity(&st.rt, &conf, key.as_deref(), &id).await {
        Ok(_) => {
            audit("ai-rozbor-treninku", ID);
            activity_get(State(st.clone()), Path(id)).await
        }
        Err(e) if e.message == peaka_core::tr!("aktivita nenalezena") => err(StatusCode::NOT_FOUND, e.message),
        Err(e) => err(StatusCode::BAD_GATEWAY, e.message),
    }
}

#[derive(Clone)]
struct Web {
    rt: Arc<Runtime>,
    busy: Arc<tokio::sync::Mutex<()>>,
}

#[derive(Default)]
pub struct AiAnalysis;

impl Module for AiAnalysis {
    fn manifest(&self) -> &'static Manifest {
        &MANIFEST
    }

    fn router(&self, rt: Arc<Runtime>) -> Option<Router> {
        Some(
            Router::new()
                .route("/data", get(data))
                .route("/rozbor/{id}", get(detail))
                .route("/nahled", get(preview))
                .route("/nastaveni", axum::routing::put(conf_put).delete(conf_delete))
                .route("/analyzovat", post(run_now))
                .route("/aktivita/{id}", get(activity_get).post(activity_run))
                .with_state(Web { rt, busy: Default::default() }),
        )
    }

    /// Štítek přes AI (#347): jen pro přihlášeného s nastaveným serverem modelu.
    fn label_ready(&self, rt: &Runtime) -> bool {
        auth::current().is_some_and(|u| conf_of(rt, &u.name).ok().flatten().is_some())
    }

    fn food_label(&self, rt: Arc<Runtime>, images: Vec<String>) -> peaka_core::jobs::BoxFuture<Result<peaka_core::food::LabelRead>> {
        let conf = auth::current().and_then(|u| conf_of(&rt, &u.name).ok().flatten().map(|c| (user_key(&rt, &u.name, &c.base), c)));
        Box::pin(async move {
            let Some((key, c)) = conf else { anyhow::bail!(peaka_core::tr!("nastav server modelu v AI rozboru")) };
            label::read(&llm::client(), &c.base, key.as_deref(), &c.model, &images).await.map_err(|e| anyhow::anyhow!(e.message))
        })
    }

    fn dish_ready(&self, rt: &Runtime) -> bool {
        self.label_ready(rt)
    }

    fn dish_draft(&self, rt: Arc<Runtime>, ask: peaka_core::dishes::DishAsk) -> peaka_core::jobs::BoxFuture<Result<peaka_core::dishes::AiDish>> {
        let conf = auth::current().and_then(|u| conf_of(&rt, &u.name).ok().flatten().map(|c| (user_key(&rt, &u.name, &c.base), c)));
        Box::pin(async move {
            let Some((key, c)) = conf else { anyhow::bail!(peaka_core::tr!("nastav server modelu v AI rozboru")) };
            recipe::draft(&llm::client(), &c.base, key.as_deref(), &c.model, &c.lang, &ask).await.map_err(|e| anyhow::anyhow!(e.message))
        })
    }

    /// Sekce „AI rozbor tréninku“ v detailu aktivity: uložený rozbor a jestli jde vytvořit.
    fn activity_data(&self, rt: &Runtime, activity_id: &str) -> Option<serde_json::Value> {
        act_view(rt, activity_id, false).ok().and_then(|v| serde_json::to_value(v).ok())
    }

    fn jobs(&self) -> Vec<JobSpec> {
        vec![JobSpec::new("rozbor", peaka_core::tr!("Týdenní AI rozbor"), std::time::Duration::from_secs(6 * 3600), job)]
    }

    fn cards(&self, rt: &Runtime) -> Vec<Card> {
        let Ok(all) = insights(rt, false) else { return vec![] };
        let Some(i) = all.first() else { return vec![] };
        let fresh = NaiveDate::parse_from_str(&i.date, "%Y-%m-%d").is_ok_and(|d| Local::now().date_naive() - d < Duration::days(14));
        if !fresh {
            return vec![];
        }
        let (value, tone) = match i.analysis.status.as_str() {
            "good" => (peaka_core::tr!("Dobře"), "ok"),
            "caution" => (peaka_core::tr!("Pozor"), "warn"),
            "warning" => (peaka_core::tr!("Riziko"), "bad"),
            _ => (peaka_core::tr!("V pořádku"), ""),
        };
        vec![Card {
            module: "",
            title: peaka_core::tr!("AI rozbor").into(),
            value: value.into(),
            unit: String::new(),
            note: if i.analysis.headline.is_empty() { i.analysis.summary.clone() } else { i.analysis.headline.clone() },
            tone,
            href: "/m/ai-analysis".into(),
            permission: Some("ai-analysis:read"),
        }]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use peaka_core::store::Store;

    async fn fake() -> String {
        async fn models() -> Json<serde_json::Value> {
            Json(serde_json::json!({"data": [{"id": "llama3.1:latest"}]}))
        }
        async fn chat(Json(body): Json<serde_json::Value>) -> Response {
            if body.pointer("/response_format/type").and_then(|t| t.as_str()) == Some("json_schema") {
                // jako starší Ollama: json_schema nezná
                return StatusCode::BAD_REQUEST.into_response();
            }
            let user = body.pointer("/messages/1/content").and_then(|c| c.as_str()).unwrap_or("");
            assert!(user.contains("\"weekly\"") && !user.contains("Stromovka"));
            Json(serde_json::json!({"choices": [{"message": {"content": "{\"status\":\"caution\",\"headline\":\"Málo spánku\",\"summary\":\"Objem stabilní.\",\"risks\":[{\"kind\":\"sleep\",\"level\":\"medium\",\"text\":\"Spíš 6 h.\"}],\"recommendations\":[{\"date\":null,\"text\":\"Jdi dřív spát.\"}]}"}}]})).into_response()
        }
        let app = Router::new().route("/v1/models", get(models)).route("/v1/chat/completions", post(chat));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        format!("http://{addr}/v1")
    }

    #[tokio::test]
    async fn rozbor_proti_lokalnimu_serveru() {
        let base = fake().await;
        let dir = std::env::temp_dir().join(format!("peaka-ai-analysis-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let rt = Runtime::with_env(Store::open(&dir).unwrap(), vec![], Box::new(|_| None)).unwrap();
        llm::verify(&llm::client(), &base, None, "llama3.1").await.unwrap();
        assert!(llm::verify(&llm::client(), &base, None, "gpt-4o").await.is_err());

        let conf = Conf { base, model: "llama3.1".into(), lang: "cs".into() };
        let today = NaiveDate::from_ymd_opt(2026, 3, 18).unwrap();
        let ins = run(&rt, &conf, None, today).await.unwrap();
        assert_eq!(ins.analysis.status, "caution");
        let all = insights(&rt, true).unwrap();
        assert_eq!(all.len(), 1);
        assert!(all[0].input.as_ref().unwrap().get("weekly").is_some());
        // druhý rozbor téhož dne přepíše první
        run(&rt, &conf, None, today).await.unwrap();
        assert_eq!(insights(&rt, false).unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn klic_k_openai_sdileny_s_prevodem_planu() {
        let dir = std::env::temp_dir().join(format!("peaka-ai-key-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let rt = Runtime::with_env(Store::open(&dir).unwrap(), vec![], Box::new(|_| None)).unwrap();
        let openai = "https://api.openai.com/v1";
        let nas = "http://nas:11434/v1";
        assert_eq!(user_key(&rt, "a", openai), None);
        // klíč uložený u převodu plánu
        rt.secrets.set("a", peaka_core::secrets::OPENAI_KEY, "sk-ulozeny-u-prevodu-planu").unwrap();
        assert_eq!(user_key(&rt, "a", openai).as_deref(), Some("sk-ulozeny-u-prevodu-planu"));
        assert_eq!(user_key(&rt, "a", nas), None, "klíč k OpenAI nejde na jiný server");
        assert_eq!(user_key(&rt, "b", openai), None, "klíč je osobní");
        // starý klíč přímo v AI rozboru funguje dál, dokud sdílený chybí
        rt.secrets.set("b", SECRET_KEY, "sk-stary-v-ai-rozboru-123").unwrap();
        assert_eq!(user_key(&rt, "b", openai).as_deref(), Some("sk-stary-v-ai-rozboru-123"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mimo_domaci_sit() {
        assert!(external("https://api.openai.com/v1"));
        assert!(!external("http://192.168.1.10:11434/v1"));
        assert!(!external("http://nas.local:11434/v1"));
        assert!(!external("http://ollama:11434/v1"));
        assert!(!external("http://localhost:11434/v1"));
        assert!(external("http://8.8.8.8/v1"));
    }
}
