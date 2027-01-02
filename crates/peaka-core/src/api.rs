//! JSON API pro webovou aplikaci (`web/`) a servírování jejího sestaveného buildu pod `/app`.
//!
//! API je za stejným přihlášením jako zbytek aplikace ([`crate::auth::protect`]): relace z cookie,
//! zápisy s hlavičkou `X-CSRF-Token` (hodnotu vrací `GET /api/v1/me`).

use crate::{auth, runtime::Runtime};
use axum::{
    body::Body,
    extract::{Path as UrlPath, State},
    http::{header, HeaderValue, StatusCode},
    response::{IntoResponse, Json, Response},
    routing::get,
    Router,
};
use serde::Serialize;
use std::{
    path::{Component, Path, PathBuf},
    sync::Arc,
};

/// Položka menu webové aplikace. `legacy` = stránka zatím existuje jen ve staré HTML verzi.
/// `group`: `hlavni` | `analyza` | `nastaveni` | `stranka` (odkaz na stránce `parent`, ne v menu) (#194).
#[derive(Serialize, Debug, PartialEq)]
pub struct NavItem {
    pub label: String,
    pub href: String,
    pub group: &'static str,
    pub legacy: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// ikona ze sady Lucide (#199)
    pub icon: &'static str,
}

#[derive(Serialize)]
struct Me {
    name: String,
    role: String,
    csrf: String,
    can: Can,
    /// Sportovec, jehož data uživatel vidí (#185).
    athlete: i64,
    /// Zvolený jazyk rozhraní; `None` = podle prohlížeče (#216).
    lang: Option<String>,
    /// Adresa profilové fotky (#246), `None` = bez fotky.
    avatar: Option<String>,
    /// Verze aplikace z `Cargo.toml` (#279).
    version: &'static str,
}

#[derive(Serialize)]
struct Can {
    sync: bool,
    users: bool,
    tokens: bool,
    /// zapisovat RPE u aktivity a ranní check-in (#248)
    activities: bool,
    wellness: bool,
    /// měnit profil sportovce (#266)
    profile: bool,
    /// zapisovat jídla a potraviny (#344)
    food: bool,
}

/// Cesty menu (jádro a moduly) → stránky webové aplikace; stejné staré adresy přesměrují.
const PORTED: &[(&str, &str)] = &[
    ("/", "/app/"),
    ("/activities", "/app/aktivity"),
    ("/kalendar", "/app/kalendar"),
    ("/zavody", "/app/zavody"),
    ("/jidlo", "/app/jidlo"),
    ("/zony", "/app/zony"),
    ("/moduly", "/app/moduly"),
    ("/joby", "/app/joby"),
    ("/ucet", "/app/ucet"),
    ("/uzivatele", "/app/uzivatele"),
    ("/tokeny", "/app/tokeny"),
    ("/audit", "/app/audit"),
    ("/vzhled", "/app/vzhled"),
];

/// Hlavní stránka modulu `/m/<id>` je vždy ve webové aplikaci (`/app/m/<id>`); vlastní HTML moduly nemají (#75).
/// Dřív se vyjmenovávaly a nový modul (AI rozbor) v seznamu chyběl, odkaz pak vracel 404 (#300).
fn module_page(path: &str) -> Option<String> {
    let id = path.strip_prefix("/m/")?.trim_end_matches('/');
    (!id.is_empty() && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')).then(|| format!("/app/m/{id}"))
}

fn ported(path: &str) -> (String, bool) {
    match PORTED.iter().find(|(old, _)| *old == path).map(|(_, new)| new.to_string()).or_else(|| module_page(path)) {
        Some(new) => (new, false),
        None => (path.to_string(), true),
    }
}

/// Menu podle zapnutých modulů a oprávnění (#194): hlavní menu, Analýza, Nastavení
/// a odkazy modulů na stránkách jádra (Import souboru u Aktivit, AI převod v Kalendáři…).
pub fn nav(rt: &Runtime) -> Vec<NavItem> {
    use crate::module::NavPlace;
    let analysis_core = ["/zony"];
    let settings_core = ["/moduly", "/joby"];
    let mut items: Vec<NavItem> = vec![];
    let mut settings: Vec<NavItem> = vec![];
    for (label, path) in rt.nav() {
        let (href, legacy) = ported(&path);
        let (place, module_icon) = rt.nav_place(&path);
        let (group, parent) = if settings_core.contains(&path.as_str()) {
            ("nastaveni", None)
        } else if analysis_core.contains(&path.as_str()) {
            ("analyza", None)
        } else {
            match place {
                NavPlace::Main => ("hlavni", None),
                NavPlace::Analysis => ("analyza", None),
                NavPlace::Page(p) => ("stranka", Some(ported(p).0)),
            }
        };
        let icon = match path.as_str() {
            "/" => "layout-dashboard",
            "/activities" => "activity",
            "/kalendar" => "calendar-days",
            "/zavody" => "flag",
            "/jidlo" => "utensils",
            "/zony" => "gauge",
            _ if module_icon.is_empty() => "circle-dot",
            _ => module_icon,
        };
        let item = NavItem { label, href, group, legacy, parent, icon };
        if group == "nastaveni" {
            settings.push(item);
        } else {
            items.push(item);
        }
    }
    if let Some(u) = auth::current() {
        let mut extra = |label: &str, path: &str| {
            let (href, legacy) = ported(path);
            settings.push(NavItem { label: label.into(), href, group: "nastaveni", legacy, parent: None, icon: "settings" });
        };
        if u.allows("users:manage") {
            extra(crate::tr!("Uživatelé"), "/uzivatele");
        }
        if u.allows("tokens:manage") {
            extra(crate::tr!("Tokeny"), "/tokeny");
        }
        if u.allows("users:manage") {
            extra(crate::tr!("Audit"), "/audit");
        }
        // systém vzhledu (#236): pro každého přihlášeného, nemá data
        extra(crate::tr!("Vzhled"), "/vzhled");
    }
    items.extend(settings);
    // pořadí v rámci skupiny: nejčastěji používané nahoře, neznámé (nové moduly) na konci skupiny
    const ORDER: &[&str] = &[
        "/app/m/progress", "/app/m/readiness", "/app/zony", "/app/m/body", "/app/m/sheet", "/app/m/costs",
        "/app/moduly", "/app/joby", "/app/uzivatele", "/app/tokeny", "/app/audit", "/app/vzhled",
    ];
    let rank = |i: &NavItem| {
        let g = ["hlavni", "analyza", "stranka", "nastaveni"].iter().position(|x| *x == i.group).unwrap_or(9);
        (g, if g == 0 { 0 } else { ORDER.iter().position(|h| *h == i.href).unwrap_or(ORDER.len()) })
    };
    items.sort_by_key(rank);
    items
}

async fn me() -> Response {
    let Some(u) = auth::current() else {
        return (StatusCode::UNAUTHORIZED, crate::tr!("nepřihlášeno")).into_response();
    };
    let can = Can { sync: u.allows("jobs:run"), users: u.allows("users:manage"), tokens: u.allows("tokens:manage"),
        activities: u.allows("activities:write"), wellness: u.allows("wellness:write"), profile: u.allows("profile:write"), food: u.allows("food:write") };
    Json(Me { name: u.name.clone(), role: u.role.label().to_string(), csrf: u.csrf.clone(), can, athlete: u.athlete, lang: u.lang.clone(), avatar: u.avatar.clone(), version: env!("CARGO_PKG_VERSION") }).into_response()
}

async fn overview(State(rt): State<Arc<Runtime>>) -> Response {
    match crate::overview::build(&rt, chrono::Local::now().date_naive()) {
        Ok(o) => Json(o).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")).into_response(),
    }
}

async fn nav_handler(State(rt): State<Arc<Runtime>>) -> Json<Vec<NavItem>> {
    Json(nav(&rt))
}

/// Routy API v1 a sestavené webové aplikace z adresáře `web_dir` (např. `web/dist`).
pub fn router(rt: Arc<Runtime>, web_dir: PathBuf) -> Router {
    let web = Arc::new(web_dir);
    let api = Router::new().route("/api/v1/me", get(me)).route("/api/v1/nav", get(nav_handler))
        .route("/api/v1/prehled", get(overview))
        .with_state(rt.clone())
        .merge(crate::activity_api::router(rt.clone()))
        .merge(crate::calendar_api::router(rt.clone()))
        .merge(crate::watch_api::router(rt.clone()))
        .merge(crate::admin_api::router(rt.clone()))
        .merge(crate::zones::router(rt.clone()))
        .merge(crate::athlete::router(rt.clone()))
        .merge(crate::widget::router(rt.clone()))
        .merge(crate::food::router(rt.clone()))
        .merge(crate::dishes::router(rt.clone()))
        .merge(crate::wellness::router(rt));
    let app = Router::new()
        .route("/app", get(|| async { (StatusCode::PERMANENT_REDIRECT, [(header::LOCATION, "/app/")]) }))
        .route("/app/", get(index))
        .route("/app/{*path}", get(asset))
        .with_state(web);
    api.merge(app)
}

/// Adresa stránky ve webové aplikaci pro starou adresu (záložky, odkazy z dřívějších verzí).
pub fn app_path(path: &str) -> Option<String> {
    if let Some((_, new)) = PORTED.iter().find(|(old, _)| *old == path) {
        return Some(new.to_string());
    }
    if let Some(new) = module_page(path) {
        return Some(new);
    }
    let parts: Vec<&str> = path.trim_end_matches('/').split('/').skip(1).collect();
    match parts.as_slice() {
        ["aktivity", id] => Some(format!("/app/aktivity/{id}")),
        ["plan"] | ["plan", _] => Some("/app/kalendar".into()),
        _ => None,
    }
}

/// Přesměruje GET na staré HTML stránky (odstraněné v #81) do webové aplikace, i s parametry.
pub async fn legacy_redirect(req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    if req.method() == axum::http::Method::GET || req.method() == axum::http::Method::HEAD {
        if let Some(new) = app_path(req.uri().path()) {
            let to = match req.uri().query() {
                Some(q) => format!("{new}?{q}"),
                None => new,
            };
            return axum::response::Redirect::permanent(&to).into_response();
        }
    }
    next.run(req).await
}

async fn index(State(dir): State<Arc<PathBuf>>) -> Response {
    file(&dir, "index.html").await
}

/// Soubor buildu; neznámá cesta bez přípony vrací `index.html` (směrování dělá aplikace).
async fn asset(State(dir): State<Arc<PathBuf>>, UrlPath(path): UrlPath<String>) -> Response {
    let Some(rel) = safe_rel(&path) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if dir.join(&rel).is_file() {
        file(&dir, &rel.to_string_lossy()).await
    } else if rel.extension().is_none() {
        file(&dir, "index.html").await
    } else {
        StatusCode::NOT_FOUND.into_response()
    }
}

/// Relativní cesta bez `..`, kořene a skrytých souborů.
fn safe_rel(path: &str) -> Option<PathBuf> {
    let p = Path::new(path);
    let ok = p.components().all(|c| matches!(c, Component::Normal(s) if !s.to_string_lossy().starts_with('.')));
    (ok && !path.is_empty()).then(|| p.to_path_buf())
}

fn mime(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        // čtečka čárových kódů (#346): bez správného typu prohlížeč wasm nespustí
        "wasm" => "application/wasm",
        "webmanifest" => "application/manifest+json",
        _ => "application/octet-stream",
    }
}

async fn file(dir: &Path, rel: &str) -> Response {
    match tokio::fs::read(dir.join(rel)).await {
        Ok(bytes) => {
            // soubory v assets/ mají v názvu otisk obsahu, index.html se musí načíst vždy znovu
            let cache = if rel.starts_with("assets/") { "public, max-age=31536000, immutable" } else { "no-cache" };
            let mut r = Response::new(Body::from(bytes));
            let h = r.headers_mut();
            h.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime(rel)));
            h.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
            h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
            r
        }
        Err(_) if rel == "index.html" => {
            (StatusCode::SERVICE_UNAVAILABLE, crate::tr!("webová aplikace není sestavená (adresář PEAKA_WEB)")).into_response()
        }
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn menu_podle_mista() {
        let dir = std::env::temp_dir().join(format!("peaka-nav-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let rt = crate::runtime::Runtime::new(crate::store::Store::open(&dir).unwrap(), vec![]).unwrap();
        let items = super::nav(&rt);
        let g = |href: &str| items.iter().find(|i| i.href == href).map(|i| i.group);
        assert_eq!(g("/app/"), Some("hlavni"));
        assert_eq!(g("/app/aktivity"), Some("hlavni"));
        assert_eq!(g("/app/zony"), Some("analyza"));
        assert_eq!(items.iter().find(|i| i.href == "/app/aktivity").map(|i| i.icon), Some("activity"));
        assert!(items.iter().all(|i| !i.icon.is_empty()), "každá položka má ikonu");
        assert_eq!(g("/app/moduly"), Some("nastaveni"));
        assert_eq!(g("/app/joby"), Some("nastaveni"));
        assert!(items.iter().all(|i| i.href != "/app/ucet"), "účet je v nabídce účtu, ne v menu");
        let pos = |grp: &str| items.iter().position(|i| i.group == grp).unwrap();
        assert!(pos("hlavni") < pos("nastaveni") && pos("analyza") < pos("nastaveni"), "nastavení na konci");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stare_adresy_do_aplikace() {
        use super::app_path;
        assert_eq!(app_path("/").as_deref(), Some("/app/"));
        assert_eq!(app_path("/activities").as_deref(), Some("/app/aktivity"));
        assert_eq!(app_path("/aktivity/garmin%3A1").as_deref(), Some("/app/aktivity/garmin%3A1"));
        assert_eq!(app_path("/aktivity/nova").as_deref(), Some("/app/aktivity/nova"));
        assert_eq!(app_path("/plan/x").as_deref(), Some("/app/kalendar"));
        assert_eq!(app_path("/m/sheet").as_deref(), Some("/app/m/sheet"));
        assert_eq!(app_path("/m/ai-analysis").as_deref(), Some("/app/m/ai-analysis"));
        assert_eq!(app_path("/m/novy-modul/").as_deref(), Some("/app/m/novy-modul"));
        assert_eq!(super::ported("/m/ai-analysis"), ("/app/m/ai-analysis".to_string(), false));
        for keep in ["/m/", "/m/sheet/data", "/m/sheet/import", "/api/v1/aktivity/x", "/app/aktivity", "/sync", "/login"] {
            assert_eq!(app_path(keep), None, "{keep}");
        }
    }

    use super::*;

    #[test]
    fn bezpecne_cesty() {
        assert!(safe_rel("assets/index-abc.js").is_some());
        assert!(safe_rel("aktivity/123").is_some());
        assert!(safe_rel("../etc/passwd").is_none());
        assert!(safe_rel("assets/../../x").is_none());
        assert!(safe_rel("/etc/passwd").is_none());
        assert!(safe_rel(".env").is_none());
        assert!(safe_rel("").is_none());
    }

    #[test]
    fn typy_souboru() {
        assert_eq!(mime("assets/a.js"), "text/javascript; charset=utf-8");
        assert_eq!(mime("index.html"), "text/html; charset=utf-8");
        assert_eq!(mime("x.bin"), "application/octet-stream");
        assert_eq!(mime("assets/zxing_reader-a.wasm"), "application/wasm");
    }

    #[tokio::test]
    async fn servirovani_buildu() {
        let dir = std::env::temp_dir().join(format!("peaka-web-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::write(dir.join("index.html"), "<html>app</html>").unwrap();
        std::fs::write(dir.join("assets/a.js"), "x").unwrap();
        let st = State(Arc::new(dir.clone()));
        let r = asset(st.clone(), UrlPath("assets/a.js".into())).await;
        assert_eq!(r.status(), StatusCode::OK);
        assert!(r.headers()[header::CACHE_CONTROL].to_str().unwrap().contains("immutable"));
        // cesta aplikace bez přípony → index.html
        let r = asset(st.clone(), UrlPath("aktivity/42".into())).await;
        assert_eq!(r.headers()[header::CONTENT_TYPE], "text/html; charset=utf-8");
        assert_eq!(asset(st.clone(), UrlPath("assets/chybi.js".into())).await.status(), StatusCode::NOT_FOUND);
        assert_eq!(asset(st, UrlPath("../x".into())).await.status(), StatusCode::NOT_FOUND);
        std::fs::remove_dir_all(dir).ok();
    }
}
