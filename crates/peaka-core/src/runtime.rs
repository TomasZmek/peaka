//! Běhové prostředí jádra: úložiště, nastavení a registr modulů (zapnutí/vypnutí za běhu).
use crate::{
    audit::audit,
    auth,
    jobs::{self, Event, JobSpec, RunResult, Scheduler},
    module::{Module, ModuleConfig},
    settings::{ModuleSettings, Settings},
    store::Store,
};
use anyhow::{anyhow, bail, Result};
use axum::{
    extract::{Request, State},
    http::{Method, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Json, Response},
    routing::post,
    Router,
};
use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
    sync::{Arc, RwLock},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModuleState {
    Disabled,
    Enabled,
    /// Zapnutý v nastavení, ale kontrola selhala; chová se jako vypnutý.
    Error(String),
}

pub type EnvFn = Box<dyn Fn(&str) -> Option<String> + Send + Sync>;

pub struct Runtime {
    /// Tajné položky nastavení modulů zadané ve webu (`<data sportovce>/module-secrets/`, 0600); klíč = id modulu.
    module_secrets: crate::secrets::Secrets,
    pub store: Store,
    /// Osobní tajné hodnoty uživatelů (`auth/secrets.json`).
    pub secrets: crate::secrets::Secrets,
    modules: Vec<Arc<dyn Module>>,
    settings: RwLock<Settings>,
    state: RwLock<HashMap<&'static str, ModuleState>>,
    settings_path: PathBuf,
    env: EnvFn,
    scheduler: Scheduler,
    events: tokio::sync::broadcast::Sender<Event>,
    /// Sportovec, jehož data runtime drží (#185).
    athlete: i64,
    /// Sportovec uživatele podle jména (nastaví aplikace z účtů); bez něj platí osobní klíče všech.
    user_athlete: std::sync::OnceLock<UserAthleteFn>,
}

pub type UserAthleteFn = Box<dyn Fn(&str) -> Option<i64> + Send + Sync>;

/// Položka menu: (popisek, cesta).
pub type Nav = Vec<(String, String)>;

impl Runtime {
    /// Načte nastavení a zapne moduly, které mají být zapnuté.
    pub fn new(store: Store, modules: Vec<Arc<dyn Module>>) -> Result<Arc<Self>> {
        Self::with_env(store, modules, Box::new(|k| std::env::var(k).ok()))
    }

    pub fn with_env(store: Store, modules: Vec<Arc<dyn Module>>, env: EnvFn) -> Result<Arc<Self>> {
        let auth_dir = store.dir().join("auth");
        Self::for_athlete(store, modules, env, 1, &auth_dir)
    }

    /// Runtime sportovce `athlete` (#185): vlastní úložiště a nastavení; osobní klíče uživatelů
    /// jsou společné v `auth_dir` (`data/auth`).
    pub fn for_athlete(store: Store, modules: Vec<Arc<dyn Module>>, env: EnvFn, athlete: i64, auth_dir: &std::path::Path) -> Result<Arc<Self>> {
        let mut ids = std::collections::HashSet::new();
        for m in &modules {
            let id = m.manifest().id;
            if !ids.insert(id) || id == crate::schema::SOURCE_MANUAL {
                bail!(crate::trf!("neplatné nebo duplicitní id modulu: {id}"));
            }
        }
        let settings_path = store.dir().join("settings.json");
        let mut settings = Settings::load(&settings_path)?;
        for m in &modules {
            let mf = m.manifest();
            settings
                .modules
                .entry(mf.id.to_string())
                .or_insert_with(|| ModuleSettings { enabled: mf.default_enabled, ..Default::default() });
        }
        let secrets = crate::secrets::Secrets::new(auth_dir);
        let module_secrets = crate::secrets::Secrets::new(&store.dir().join("module-secrets"));
        let rt = Arc::new(Runtime {
            module_secrets,
            secrets,
            store,
            modules,
            settings: RwLock::new(settings),
            state: RwLock::new(HashMap::new()),
            settings_path,
            env,
            scheduler: Scheduler::default(),
            events: tokio::sync::broadcast::channel(256).0,
            athlete,
            user_athlete: std::sync::OnceLock::new(),
        });
        for m in &rt.modules {
            rt.refresh(m.manifest().id);
        }
        rt.save()?;
        Ok(rt)
    }

    /// Sportovec, jehož data runtime drží.
    pub fn athlete(&self) -> i64 {
        self.athlete
    }

    /// Jak zjistit sportovce uživatele (z účtů); jde nastavit jen jednou.
    pub fn set_user_athlete(&self, f: UserAthleteFn) {
        let _ = self.user_athlete.set(f);
    }

    /// Uživatelé tohoto sportovce, kteří mají uloženou osobní hodnotu `key` (např. klíč k AI).
    /// Klíč jiného sportovce se nikdy nepoužije pro tato data.
    pub fn secret_owners(&self, key: &str) -> Result<Vec<String>> {
        let owners = self.secrets.owners(key)?;
        Ok(match self.user_athlete.get() {
            Some(f) => owners.into_iter().filter(|u| f(u) == Some(self.athlete)).collect(),
            None => owners,
        })
    }

    fn save(&self) -> Result<()> {
        self.settings.read().unwrap().save(&self.settings_path)
    }

    fn module(&self, id: &str) -> Result<&Arc<dyn Module>> {
        self.modules.iter().find(|m| m.manifest().id == id).ok_or_else(|| anyhow!(crate::trf!("neznámý modul {id}")))
    }

    /// Přepočítá stav modulu podle nastavení a kontroly konfigurace.
    fn refresh(&self, id: &str) -> ModuleState {
        let Ok(m) = self.module(id) else { return ModuleState::Disabled };
        let enabled = self.settings.read().unwrap().modules.get(id).is_some_and(|s| s.enabled);
        let st = if !enabled {
            ModuleState::Disabled
        } else {
            match m.check(&self.config(id)) {
                Ok(()) => ModuleState::Enabled,
                Err(e) => ModuleState::Error(format!("{e:#}")),
            }
        };
        self.state.write().unwrap().insert(m.manifest().id, st.clone());
        st
    }

    pub fn modules(&self) -> &[Arc<dyn Module>] {
        &self.modules
    }

    pub fn state(&self, id: &str) -> ModuleState {
        self.state.read().unwrap().get(id).cloned().unwrap_or(ModuleState::Disabled)
    }

    pub fn is_enabled(&self, id: &str) -> bool {
        self.state(id) == ModuleState::Enabled
    }

    /// Zapnuté moduly (pro jádro: kdo dodává data, kdo má karty…).
    pub fn enabled(&self) -> Vec<Arc<dyn Module>> {
        self.modules.iter().filter(|m| self.is_enabled(m.manifest().id)).cloned().collect()
    }

    pub fn scheduler(&self) -> &Scheduler {
        &self.scheduler
    }

    pub fn jobs_of(&self, id: &str) -> Vec<JobSpec> {
        self.module(id).map(|m| m.jobs()).unwrap_or_default()
    }

    /// Pošle událost zapnutým modulům (doručuje smyčka z `jobs::start`).
    pub fn publish(&self, event: Event) {
        let _ = self.events.send(event);
    }

    pub fn subscribe(&self) -> tokio::sync::broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    pub fn config(&self, id: &str) -> ModuleConfig {
        let Ok(m) = self.module(id) else { return ModuleConfig::default() };
        let s = self.settings.read().unwrap();
        let secret = |k: &str| self.module_secrets.get(id, k).ok().flatten().filter(|v| !v.is_empty());
        ModuleConfig::resolve_with(m.manifest(), s.modules.get(id).map(|x| &x.config), &*self.env, &secret)
    }

    /// Konec tajné hodnoty uložené z webu (`…1234`), pokud je uložená.
    pub fn config_secret_tail(&self, id: &str, key: &str) -> Option<String> {
        self.module_secrets.info(id, key).ok().flatten().map(|i| i.tail)
    }

    /// Má tajná položka hodnotu z proměnné prostředí? (pak má přednost před webem)
    pub fn config_from_env(&self, id: &str, key: &str) -> bool {
        let Ok(m) = self.module(id) else { return false };
        m.manifest().config.iter().find(|f| f.key == key).is_some_and(|f| (self.env)(f.env).is_some_and(|v| !v.is_empty()))
    }

    /// Smaže tajnou položku uloženou z webu.
    pub fn clear_config_secret(&self, id: &str, key: &str) -> Result<ModuleState> {
        let mf = self.module(id)?.manifest();
        if !mf.config.iter().any(|f| f.key == key && f.secret) {
            bail!(crate::trf!("modul {id} nemá tajné nastavení {key}"));
        }
        self.module_secrets.remove(id, key)?;
        Ok(self.refresh(id))
    }

    pub fn set_enabled(&self, id: &str, enabled: bool) -> Result<ModuleState> {
        self.module(id)?;
        self.settings.write().unwrap().modules.entry(id.to_string()).or_default().enabled = enabled;
        self.save()?;
        Ok(self.refresh(id))
    }

    /// Uloží položky konfigurace. Tajné jdou do úložiště sportovce (prázdná = beze změny), neznámé odmítne.
    pub fn set_config(&self, id: &str, values: &BTreeMap<String, String>) -> Result<ModuleState> {
        let mf = self.module(id)?.manifest();
        for k in values.keys() {
            if !mf.config.iter().any(|f| f.key == k) {
                bail!(crate::trf!("modul {id} nemá nastavení {k}"));
            }
        }
        let is_secret = |k: &str| mf.config.iter().any(|f| f.key == k && f.secret);
        for (k, v) in values.iter().filter(|(k, _)| is_secret(k)) {
            let v = v.trim();
            if v.is_empty() {
                continue;
            }
            if v.len() > 4096 || v.chars().any(char::is_control) {
                bail!(crate::trf!("{k}: neplatná hodnota"));
            }
            self.module_secrets.set(id, k, v)?;
        }
        {
            let mut s = self.settings.write().unwrap();
            let cfg = &mut s.modules.entry(id.to_string()).or_default().config;
            for (k, v) in values.iter().filter(|(k, _)| !is_secret(k)) {
                if v.trim().is_empty() {
                    cfg.remove(k);
                } else {
                    cfg.insert(k.clone(), v.trim().to_string());
                }
            }
        }
        self.save()?;
        Ok(self.refresh(id))
    }

    /// Pořadí důvěry zdrojů: z nastavení, jinak zapnuté zdroje v pořadí registrace a `manual`.
    /// Netajná nastavení modulu uložená z webu (bez env a výchozích hodnot).
    pub fn stored_config(&self, id: &str) -> BTreeMap<String, String> {
        self.settings.read().unwrap().modules.get(id).map(|s| s.config.clone()).unwrap_or_default()
    }

    pub fn trust(&self) -> Vec<String> {
        let s = self.settings.read().unwrap();
        if !s.trust.is_empty() {
            return s.trust.clone();
        }
        let mut t: Vec<String> = self.modules.iter().map(|m| m.manifest().id.to_string()).collect();
        t.push(crate::schema::SOURCE_MANUAL.into());
        t
    }

    pub fn set_trust(&self, order: Vec<String>) -> Result<()> {
        self.settings.write().unwrap().trust = order;
        self.save()
    }

    pub fn nav(&self) -> Nav {
        let mut nav: Nav = vec![
            (crate::tr!("Přehled").into(), "/".into()),
            (crate::tr!("Aktivity").into(), "/activities".into()),
            (crate::tr!("Kalendář").into(), "/kalendar".into()),
            (crate::tr!("Jídelníček").into(), "/jidlo".into()),
            (crate::tr!("Závody").into(), "/zavody".into()),
            (crate::tr!("Zóny").into(), "/zony".into()),
        ];
        for m in self.enabled() {
            let mf = m.manifest();
            for e in mf.nav {
                // axum připojí routu "/" modulu jako "/m/<id>" (bez lomítka na konci)
                let path = if e.path == "/" { "" } else { e.path };
                nav.push((e.label.into(), format!("/m/{}{path}", mf.id)));
            }
        }
        nav.push((crate::tr!("Joby").into(), "/joby".into()));
        nav.push((crate::tr!("Moduly").into(), "/moduly".into()));
        // odkazy, na které uživatel nemá oprávnění, se nezobrazí (vynucuje to auth::protect)
        nav.retain(|(_, path)| auth::required_permission(&Method::GET, path).is_none_or(|p| auth::may(&p)));
        nav
    }

    /// Místo a ikona položky menu s cestou `path` (u modulů podle manifestu; jinak hlavní menu bez ikony).
    pub fn nav_place(&self, path: &str) -> (crate::module::NavPlace, &'static str) {
        for m in self.enabled() {
            let mf = m.manifest();
            for e in mf.nav {
                let p = if e.path == "/" { "" } else { e.path };
                if format!("/m/{}{p}", mf.id) == path {
                    return (e.place, e.icon);
                }
            }
        }
        (crate::module::NavPlace::Main, "")
    }

    /// Karty modulů pro přehled webové aplikace, jen ty, na které má uživatel oprávnění.
    pub fn cards(&self) -> Vec<crate::module::Card> {
        self.enabled()
            .iter()
            .flat_map(|m| {
                let id = m.manifest().id;
                m.cards(self).into_iter().map(move |c| crate::module::Card { module: id, ..c })
            })
            .filter(|c| c.permission.is_none_or(auth::may))
            .collect()
    }

    /// Data zapnutých modulů k aktivitě pro webovou aplikaci (id modulu → JSON), podle oprávnění `<id>:read`.
    pub fn activity_data(&self, activity_id: &str) -> serde_json::Map<String, serde_json::Value> {
        self.enabled()
            .iter()
            .filter(|m| auth::may(&format!("{}:read", m.manifest().id)))
            .filter_map(|m| Some((m.manifest().id.to_string(), m.activity_data(self, activity_id)?)))
            .collect()
    }

    /// Routy jádra pro správu modulů a routy všech modulů pod `/m/<id>`.
    /// Routy vypnutého modulu vrací 404, takže zapnutí a vypnutí funguje bez restartu.
    pub fn router(self: &Arc<Self>) -> Router {
        let mut r = Router::new()
            .route("/sync", post(sync_all))
            .with_state(self.clone())
            .merge(crate::ingest::router(self.clone()));
        for m in &self.modules {
            if let Some(mr) = m.router(self.clone()) {
                let id = m.manifest().id;
                let guard = middleware::from_fn_with_state((self.clone(), id), only_enabled);
                r = r.nest(&format!("/m/{id}"), mr.layer(guard));
            }
        }
        r
    }
}

async fn only_enabled(State((rt, id)): State<(Arc<Runtime>, &'static str)>, req: Request, next: Next) -> Response {
    if rt.is_enabled(id) {
        next.run(req).await
    } else {
        (StatusCode::NOT_FOUND, crate::tr!("modul je vypnutý")).into_response()
    }
}

/// Tlačítko Synchronizovat: hned spustí všechny joby zapnutých modulů.
/// Vrací `{results: [{module, job, result, message}]}`; když některý job selže, 502 s `error`.
async fn sync_all(State(rt): State<Arc<Runtime>>) -> Response {
    audit("synchronizace", "");
    let results = jobs::run_all(&rt).await;
    let items: Vec<serde_json::Value> = results
        .iter()
        .map(|(m, j, r)| {
            let (result, message) = match r {
                RunResult::Ok(o) => ("ok", o.message.clone()),
                RunResult::Failed(e) => ("chyba", e.to_string()),
                RunResult::Skipped => ("preskoceno", crate::tr!("už běží").to_string()),
            };
            serde_json::json!({ "module": m, "job": j, "result": result, "message": message })
        })
        .collect();
    let failed: Vec<String> = results
        .iter()
        .filter_map(|(m, j, r)| match r {
            RunResult::Failed(e) => Some(format!("{m}/{j}: {e}")),
            _ => None,
        })
        .collect();
    if failed.is_empty() {
        Json(serde_json::json!({ "results": items })).into_response()
    } else {
        (StatusCode::BAD_GATEWAY, Json(serde_json::json!({ "results": items, "error": failed.join("; ") }))).into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        module::{Capability, ConfigField, Manifest, NavEntry},
        store::tests::TempDir,
    };
    use axum::body::Body;
    use tower::ServiceExt;

    static TEST: Manifest = Manifest {
        id: "test",
        name: "Testovací modul",
        description: "jen pro testy",
        version: 1,
        capabilities: &[Capability::View],
        config: &[
            ConfigField { key: "url", label: "Adresa", env: "TEST_URL", secret: false, required: true, default: None },
            ConfigField { key: "key", label: "Klíč", env: "TEST_KEY", secret: true, required: true, default: None },
        ],
        permissions: &["test:read"],
        nav: &[NavEntry { label: "Test", path: "/", place: crate::module::NavPlace::Main, icon: "circle-dot" }],
        default_enabled: false,
    };

    struct TestModule;
    impl Module for TestModule {
        fn manifest(&self) -> &'static Manifest {
            &TEST
        }
        fn router(&self, _rt: Arc<Runtime>) -> Option<Router> {
            Some(Router::new().route("/", axum::routing::get(|| async { "ahoj z modulu" })))
        }
    }

    fn runtime(dir: &TempDir, key: Option<&'static str>) -> Arc<Runtime> {
        let store = Store::open(&dir.0).unwrap();
        Runtime::with_env(
            store,
            vec![Arc::new(TestModule)],
            Box::new(move |k| (k == "TEST_KEY").then(|| key.map(String::from)).flatten()),
        )
        .unwrap()
    }

    async fn status(rt: &Arc<Runtime>, method: &str, uri: &str) -> StatusCode {
        let req = axum::http::Request::builder().method(method).uri(uri).body(Body::empty()).unwrap();
        rt.router().oneshot(req).await.unwrap().status()
    }

    #[tokio::test]
    async fn jadro_bez_modulu_funguje() {
        let dir = TempDir::new("rt-empty");
        let rt = Runtime::new(Store::open(&dir.0).unwrap(), vec![]).unwrap();
        assert_eq!(status(&rt, "POST", "/sync").await, StatusCode::OK);
        assert_eq!(rt.trust(), vec!["manual".to_string()]);
    }

    #[tokio::test]
    async fn zapnuti_vypnuti_za_behu_a_routy() {
        let dir = TempDir::new("rt-toggle");
        let rt = runtime(&dir, Some("tajne"));
        assert_eq!(rt.state("test"), ModuleState::Disabled);
        assert_eq!(status(&rt, "GET", "/m/test").await, StatusCode::NOT_FOUND);

        // bez povinné adresy skončí zapnutí chybou a modul se chová jako vypnutý
        assert!(matches!(rt.set_enabled("test", true).unwrap(), ModuleState::Error(_)));
        assert_eq!(status(&rt, "GET", "/m/test").await, StatusCode::NOT_FOUND);

        let cfg = BTreeMap::from([("url".to_string(), "http://x".to_string())]);
        assert_eq!(rt.set_config("test", &cfg).unwrap(), ModuleState::Enabled);
        assert_eq!(status(&rt, "GET", "/m/test").await, StatusCode::OK);
        assert!(rt.nav().iter().any(|(l, p)| l == "Test" && p == "/m/test"));

        rt.set_enabled("test", false).unwrap();
        assert_eq!(status(&rt, "GET", "/m/test").await, StatusCode::NOT_FOUND);
        assert!(!rt.nav().iter().any(|(l, _)| l == "Test"));
    }

    #[test]
    fn api_modulu_nevraci_tajne_hodnoty() {
        let dir = TempDir::new("rt-admin-api");
        let rt = runtime(&dir, Some("tajne-heslo"));
        rt.set_config("test", &BTreeMap::from([("url".into(), "http://x".into())])).unwrap();
        rt.set_enabled("test", true).unwrap();
        let d = crate::admin_api::modules_data(&rt);
        let m = &d.modules[0];
        assert_eq!((m.id, m.state), ("test", "enabled"));
        let key = m.config.iter().find(|c| c.key == "key").unwrap();
        assert!(key.secret && key.set && key.value.is_empty() && key.fallback.is_empty());
        let url = m.config.iter().find(|c| c.key == "url").unwrap();
        assert_eq!((url.value.as_str(), url.set), ("http://x", true));
        let json = serde_json::to_string(&serde_json::json!({ "m": format!("{:?}", d.modules) })).unwrap();
        assert!(!json.contains("tajne-heslo"), "tajná hodnota nesmí do API");
    }

    #[test]
    fn nastaveni_preziji_restart_a_tajne_hodnoty_se_neukladaji() {
        let dir = TempDir::new("rt-persist");
        let rt = runtime(&dir, Some("tajne"));
        rt.set_config("test", &BTreeMap::from([("url".into(), "http://x".into())])).unwrap();
        rt.set_enabled("test", true).unwrap();
        assert!(rt.set_config("test", &BTreeMap::from([("neni".to_string(), "x".to_string())])).is_err());
        drop(rt);
        let raw = std::fs::read_to_string(dir.0.join("settings.json")).unwrap();
        assert!(!raw.contains("tajne"));
        let rt = runtime(&dir, Some("tajne"));
        assert_eq!(rt.state("test"), ModuleState::Enabled);
        assert_eq!(rt.config("test").get("key"), Some("tajne"));

        // bez tajné hodnoty v env je modul po startu v chybě
        drop(rt);
        let rt = runtime(&dir, None);
        assert!(matches!(rt.state("test"), ModuleState::Error(_)));
    }

    #[test]
    fn tajna_hodnota_z_webu() {
        let dir = TempDir::new("rt-web-secret");
        let rt = runtime(&dir, None);
        rt.set_config("test", &BTreeMap::from([("url".into(), "http://x".into())])).unwrap();
        rt.set_enabled("test", true).unwrap();
        assert!(matches!(rt.state("test"), ModuleState::Error(_)));
        let st = rt.set_config("test", &BTreeMap::from([("key".to_string(), "klic-z-webu-1234".to_string())])).unwrap();
        assert_eq!(st, ModuleState::Enabled);
        assert_eq!(rt.config("test").get("key"), Some("klic-z-webu-1234"));
        assert_eq!(rt.config_secret_tail("test", "key").as_deref(), Some("…1234"));
        assert!(!rt.config_from_env("test", "key"));
        // prázdná hodnota tajnou položku nemaže
        rt.set_config("test", &BTreeMap::from([("key".to_string(), String::new())])).unwrap();
        assert_eq!(rt.config("test").get("key"), Some("klic-z-webu-1234"));
        let raw = std::fs::read_to_string(dir.0.join("settings.json")).unwrap();
        assert!(!raw.contains("klic-z-webu"), "tajná hodnota nepatří do settings.json");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.0.join("module-secrets/secrets.json")).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        drop(rt);
        // proměnná prostředí má přednost
        let rt = runtime(&dir, Some("z-env"));
        assert_eq!(rt.config("test").get("key"), Some("z-env"));
        assert!(rt.config_from_env("test", "key"));
        drop(rt);
        let rt = runtime(&dir, None);
        assert!(matches!(rt.clear_config_secret("test", "key").unwrap(), ModuleState::Error(_)));
        assert!(rt.clear_config_secret("test", "url").is_err(), "netajná položka se nemaže touto cestou");
    }
}
