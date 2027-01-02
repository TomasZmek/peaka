use anyhow::Result;
use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::Json,
    routing::get,
    Router,
};
use polars::prelude::*;
use peaka_core::{
    activities,
    module::Module,
    runtime::Runtime,
    schema::ACTIVITIES,
    store::Store,
    web::{col_f64, col_str},
};
use serde::Deserialize;
use std::{collections::HashMap, path::PathBuf, sync::Arc};

struct App {
    rt: Arc<Runtime>,
}

type Shared = Arc<App>;

/// Moduly zkompilované do aplikace (cargo features `mod-*`); zapínají se a nastavují na stránce Moduly.
#[allow(unused_mut, clippy::vec_init_then_push)]
fn modules() -> Result<Vec<Arc<dyn Module>>> {
    let mut m: Vec<Arc<dyn Module>> = Vec::new();
    #[cfg(feature = "mod-garmin-bridge")]
    m.push(Arc::new(peaka_mod_garmin_bridge::GarminBridge::new()?));
    #[cfg(feature = "mod-activity-map")]
    m.push(Arc::new(peaka_mod_activity_map::ActivityMap::new()?));
    #[cfg(feature = "mod-sheet")]
    m.push(Arc::new(peaka_mod_sheet::Sheet));
    #[cfg(feature = "mod-progress")]
    m.push(Arc::new(peaka_mod_progress::Progress));
    #[cfg(feature = "mod-readiness")]
    m.push(Arc::new(peaka_mod_readiness::Readiness));
    #[cfg(feature = "mod-race-prep")]
    m.push(Arc::new(peaka_mod_race_prep::RacePrep));
    #[cfg(feature = "mod-costs")]
    m.push(Arc::new(peaka_mod_costs::Costs));
    #[cfg(feature = "mod-body")]
    m.push(Arc::new(peaka_mod_body::Body));
    #[cfg(feature = "mod-plan-parser")]
    m.push(Arc::new(peaka_mod_plan_parser::PlanParser));
    #[cfg(feature = "mod-fit-import")]
    m.push(Arc::new(peaka_mod_fit_import::FitImport));
    #[cfg(feature = "mod-plan-ai")]
    m.push(Arc::new(peaka_mod_plan_ai::PlanAi::default()));
    #[cfg(feature = "mod-ai-analysis")]
    m.push(Arc::new(peaka_mod_ai_analysis::AiAnalysis));
    #[cfg(feature = "mod-energy")]
    m.push(Arc::new(peaka_mod_energy::Energy));
    #[cfg(feature = "mod-openfoodfacts")]
    m.push(Arc::new(peaka_mod_openfoodfacts::OpenFoodFacts::new()?));
    #[cfg(feature = "mod-nutridatabaze")]
    m.push(Arc::new(peaka_mod_nutridatabaze::NutriDatabaze));
    #[cfg(feature = "mod-usda")]
    m.push(Arc::new(peaka_mod_usda::Usda::new()?));
    Ok(m)
}

fn strs(v: &[String]) -> Vec<&str> {
    v.iter().map(String::as_str).collect()
}

impl App {
    fn store(&self) -> &Store {
        &self.rt.store
    }

    fn trust(&self) -> Vec<String> {
        self.rt.trust()
    }

    /// Aktivity bez duplicit z více zdrojů.
    fn activities(&self) -> anyhow::Result<Option<DataFrame>> {
        Ok(match self.store().read(&ACTIVITIES)? {
            Some(df) => Some(activities::dedupe(&df, &strs(&self.trust()))?),
            None => None,
        })
    }
}

fn ise<E: std::fmt::Display>(e: E) -> (StatusCode, String) {
    (StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
}

#[derive(Deserialize)]
struct VolQ {
    period: Option<String>,
}

async fn api_volume(State(app): State<Shared>, Query(q): Query<VolQ>) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let period = match q.period.as_deref() {
        Some("month") => "month",
        _ => "week",
    };
    let acts = app.activities().map_err(ise)?.ok_or((StatusCode::NOT_FOUND, "bez dat".into()))?;
    let v = activities::volume(&acts, period).map_err(ise)?;
    let labels = col_str(&v, period);
    let (km, h, runs) = (col_f64(&v, "km"), col_f64(&v, "hours"), col_f64(&v, "runs"));
    let rows: Vec<_> = (0..v.height())
        .map(|i| serde_json::json!({ "period": labels[i], "km": km[i], "hours": h[i], "runs": runs[i] }))
        .collect();
    Ok(Json(serde_json::json!(rows)))
}

/// `peaka healthcheck`: pro HEALTHCHECK v Dockerfile (obraz nemá curl). Zeptá se vlastního `/health`.
fn healthcheck() -> Result<()> {
    use std::io::{Read, Write};
    let bind = std::env::var("BIND").unwrap_or_else(|_| "0.0.0.0:8080".into());
    let port = bind.rsplit(':').next().unwrap_or("8080");
    let mut s = std::net::TcpStream::connect(format!("127.0.0.1:{port}"))?;
    s.set_read_timeout(Some(std::time::Duration::from_secs(4)))?;
    s.write_all(b"GET /health HTTP/1.0\r\nHost: localhost\r\n\r\n")?;
    let mut resp = String::new();
    s.read_to_string(&mut resp)?;
    anyhow::ensure!(resp.starts_with("HTTP/1.0 200") || resp.starts_with("HTTP/1.1 200"), "neočekávaná odpověď");
    Ok(())
}

/// Proměnná prostředí `PEAKA_<jméno>`, jinak `RUNLAB_<jméno>` z doby před přejmenováním (#211).
fn env_var(name: &str) -> Option<String> {
    std::env::var(format!("PEAKA_{name}")).or_else(|_| std::env::var(format!("RUNLAB_{name}"))).ok()
}

fn data_dir() -> PathBuf {
    PathBuf::from(env_var("DATA").unwrap_or_else(|| "./data".into()))
}

/// `peaka admin reset-password <jméno>`: obnova přístupu z terminálu kontejneru (BLUEPRINT kap. 6.3).
fn admin(args: &[String]) -> Result<()> {
    match args {
        [cmd, name] if cmd == "reset-password" => {
            let auth = peaka_core::auth::Auth::open(&data_dir().join("auth"))?;
            let pw = auth.reset_password(name)?;
            println!("Nové heslo pro {name}: {pw}");
            println!("Všechna jeho přihlášení byla zrušena. Po přihlášení si heslo změň na stránce Účet.");
            Ok(())
        }
        [cmd, name] if cmd == "disable-2fa" => {
            let auth = peaka_core::auth::Auth::open(&data_dir().join("auth"))?;
            auth.totp_disable(name, None)?;
            println!("Druhý faktor uživatele {name} je vypnutý (ztracený telefon). Znovu ho zapne na stránce Účet.");
            Ok(())
        }
        [cmd] if cmd == "users" => {
            let auth = peaka_core::auth::Auth::open(&data_dir().join("auth"))?;
            for u in auth.users()? {
                let state = if !u.active { "zablokovaný" } else if u.locked() { "dočasně zamčený" } else { "aktivní" };
                println!("{}\t{}\t{state}\t2FA: {}", u.name, u.role.as_str(), if u.has_totp() { "ano" } else { "ne" });
            }
            Ok(())
        }
        _ => anyhow::bail!(peaka_core::tr!("použití: peaka admin reset-password <jméno> | disable-2fa <jméno> | users")),
    }
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("healthcheck") => healthcheck(),
        Some("admin") => admin(&args[1..]),
        _ => serve(),
    }
}

/// Adresář se sestavenou webovou aplikací (`web/dist`); v obrazu `/usr/share/peaka/web`.
fn web_dir(env: &HashMap<String, String>) -> PathBuf {
    PathBuf::from(env.get("PEAKA_WEB").or_else(|| env.get("RUNLAB_WEB")).cloned().unwrap_or_else(|| "web/dist".into()))
}

/// Sportovci a jejich runtime (#185). Sportovec 1 má data v kořeni `data/` (jako dřív),
/// další v `data/athletes/<id>/`. Každý má vlastní úložiště, nastavení modulů a joby.
struct Athletes {
    data: PathBuf,
    web: PathBuf,
    auth: Arc<peaka_core::auth::Auth>,
    open: std::sync::Mutex<HashMap<i64, Router>>,
}

impl Athletes {
    fn dir(&self, id: i64) -> PathBuf {
        if id == 1 {
            self.data.clone()
        } else {
            self.data.join("athletes").join(id.to_string())
        }
    }

    /// Router sportovce; při prvním použití otevře jeho úložiště a spustí joby.
    fn router(&self, id: i64) -> Result<Router> {
        if let Some(r) = self.open.lock().unwrap().get(&id) {
            return Ok(r.clone());
        }
        anyhow::ensure!(self.auth.athletes().contains(&id), "sportovec {id} neexistuje");
        // Jen sportovec 1 přebírá konfiguraci modulů z prostředí (Garmin most, klíče k mapám…);
        // ostatní by jinak stahovali cizí data. Vlastní nastavení dostanou v dalším kroku (#178).
        let env: peaka_core::runtime::EnvFn =
            if id == 1 { Box::new(|k| std::env::var(k).ok()) } else { Box::new(|_| None) };
        let rt = Runtime::for_athlete(Store::open(self.dir(id))?, modules()?, env, id, &self.data.join("auth"))?;
        let auth = self.auth.clone();
        rt.set_user_athlete(Box::new(move |u| auth.athlete_of(u)));
        for m in rt.modules() {
            let mid = m.manifest().id;
            if let peaka_core::runtime::ModuleState::Error(e) = rt.state(mid) {
                tracing::warn!("sportovec {id}: modul {mid} je zapnutý, ale nefunguje: {e}");
            }
        }
        // plánovač jobů modulů (synchronizace apod.) a doručování událostí
        peaka_core::jobs::start(&rt);
        let app = Arc::new(App { rt: rt.clone() });
        let router = Router::new()
            .route("/api/volume", get(api_volume))
            .with_state(app)
            .merge(rt.router())
            // webová aplikace pod /app a její JSON API (#75); staré adresy stránek do ní přesměrují (#81)
            .merge(peaka_core::api::router(rt.clone(), self.web.clone()))
            .layer(axum::middleware::from_fn(peaka_core::api::legacy_redirect));
        let mut open = self.open.lock().unwrap();
        Ok(open.entry(id).or_insert(router).clone())
    }
}

/// Požadavek přihlášeného uživatele jde na data jeho sportovce.
async fn dispatch(State(athletes): State<Arc<Athletes>>, req: axum::extract::Request) -> axum::response::Response {
    use axum::response::IntoResponse;
    use tower::ServiceExt;
    let id = peaka_core::auth::current().map(|u| u.athlete).unwrap_or(1);
    match athletes.router(id) {
        Ok(r) => r.oneshot(req).await.into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")).into_response(),
    }
}

/// Celá aplikace: sportovci, jejich joby a přihlášení.
fn app(data: &std::path::Path, web: PathBuf, auth: Arc<peaka_core::auth::Auth>) -> Result<Router> {
    let athletes = Arc::new(Athletes { data: data.to_path_buf(), web, auth: auth.clone(), open: Default::default() });
    // joby všech sportovců běží od startu, ne až po prvním přihlášení
    for id in auth.athletes() {
        let _ = athletes.router(id)?;
    }
    let router = Router::new().route("/health", get(|| async { "ok" })).fallback(dispatch).with_state(athletes);
    // celá aplikace za přihlášením (jen /health, /login a /prvni-spusteni jsou veřejné)
    Ok(peaka_core::auth::protect(auth, router))
}

#[tokio::main]
async fn serve() -> Result<()> {
    tracing_subscriber::fmt::init();
    let env: HashMap<String, String> = std::env::vars().collect();
    let data = data_dir();
    let auth = peaka_core::auth::Auth::open(&data.join("auth"))?;
    if let Some(code) = auth.setup_code() {
        tracing::warn!("první spuštění: na /prvni-spusteni vytvoř správce, jednorázový kód: {code}");
    }
    let router = app(&data, web_dir(&env), auth)?;
    let addr = env.get("BIND").cloned().unwrap_or_else(|| "0.0.0.0:8080".into());
    tracing::info!("poslouchám na {addr}");
    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, router.into_make_service_with_connect_info::<std::net::SocketAddr>()).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use peaka_core::auth::{Auth, Role};
    use tower::ServiceExt;

    async fn call(app: &Router, method: &str, path: &str, token: &str, body: Option<serde_json::Value>) -> (StatusCode, serde_json::Value) {
        let mut req = axum::http::Request::builder().method(method).uri(path).header("authorization", format!("Bearer {token}"));
        if body.is_some() {
            req = req.header("content-type", "application/json");
        }
        let req = req.body(body.map(|b| Body::from(b.to_string())).unwrap_or_default()).unwrap();
        let r = app.clone().oneshot(req).await.unwrap();
        let st = r.status();
        let bytes = axum::body::to_bytes(r.into_body(), 1 << 20).await.unwrap();
        (st, serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null))
    }

    #[tokio::test]
    async fn data_sportovcu_oddelena() {
        let dir = std::env::temp_dir().join(format!("peaka-athletes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let auth = Auth::open(&dir.join("auth")).unwrap();
        auth.create_user("tomas", "dlouhe-heslo-1", Role::Admin).unwrap();
        auth.create_user_for("petr", "dlouhe-heslo-2", Role::Athlete, 2).unwrap();
        let (_, t1) = auth.create_token("tomas", "test", vec!["*".into()], None).unwrap();
        let (_, t2) = auth.create_token("petr", "test", vec!["activities:*".into()], None).unwrap();
        let app = app(&dir, dir.join("web"), auth.clone()).unwrap();
        assert!(dir.join("athletes/2").is_dir(), "další sportovec má vlastní adresář");

        let act = serde_json::json!({"date": "2030-01-05", "type": "running", "distance_km": "10", "duration": "55:00", "name": "Syntetický běh"});
        assert_eq!(call(&app, "POST", "/api/v1/aktivity", &t2, Some(act)).await.0, StatusCode::CREATED);
        let (st, mine) = call(&app, "GET", "/api/v1/aktivity", &t2, None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(mine["items"].as_array().unwrap().len(), 1);
        let (_, other) = call(&app, "GET", "/api/v1/aktivity", &t1, None).await;
        assert_eq!(other["items"].as_array().unwrap().len(), 0, "sportovec 1 nevidí aktivity sportovce 2");
        let (_, me) = call(&app, "GET", "/api/v1/me", &t2, None).await;
        assert_eq!(me["athlete"], 2);

        // přeřazení účtu: další požadavek jde na data sportovce 1
        auth.set_athlete("petr", 1).unwrap();
        let (_, now) = call(&app, "GET", "/api/v1/aktivity", &t2, None).await;
        assert_eq!(now["items"].as_array().unwrap().len(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
