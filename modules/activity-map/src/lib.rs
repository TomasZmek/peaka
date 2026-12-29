//! Modul `activity-map`: mapa trasy v detailu aktivity (#55).
//!
//! Poskytovatel podkladů se volí v nastavení (`provider`): `osm` (výchozí), `seznam` = Mapy.com (#58);
//! Google (#59) přijde. Dlaždice Mapy.com Peaka jen přeposílá (API klíč zůstává na serveru) a na disk je
//! neukládá, mezipaměť má jen prohlížeč; na mapě je logo a autorství Mapy.com. Mapu kreslí přibalený Leaflet, dlaždice OSM stahuje Peaka sám
//! (`/m/activity-map/dlazdice/{z}/{x}/{y}`) a drží je v mezipaměti na disku, takže prohlížeč
//! s OSM nemluví a opakované zobrazení nic neposílá ven. Pravidla OSM pro dlaždice:
//! User-Agent s odkazem na projekt, nejvýš 2 souběžná stahování, mezipaměť (zde 30 dní), autorství.
use anyhow::{bail, Context, Result};
use axum::{
    extract::{Path as UrlPath, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Router,
};
use peaka_core::{
    module::{Capability, ConfigField, Manifest, Module, ModuleConfig},
    runtime::Runtime,
    web::col_f64,
};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime},
};
use tokio::sync::Semaphore;

pub const ID: &str = "activity-map";
pub const OSM_TILES: &str = "https://tile.openstreetmap.org/{z}/{x}/{y}.png";
/// REST API Mapy.com: dlaždice podle mapové sady (`{set}`), klíč v parametru `apikey`.
pub const MAPY_BASE: &str = "https://api.mapy.com";
pub const MAPY_SETS: &[&str] = &["outdoor", "basic", "winter", "aerial"];
const MAPY_LOGO: &str = "/img/api/logo.svg";
const USER_AGENT: &str = concat!("peaka/", env!("CARGO_PKG_VERSION"), " (self-hosted; +https://github.com/tomaszmek/peaka)");
/// Jak dlouho je dlaždice v mezipaměti čerstvá (OSM chce aspoň 7 dní).
const FRESH: Duration = Duration::from_secs(30 * 24 * 3600);
const MAX_ZOOM: u32 = 19;
const MAX_TILE_BYTES: usize = 2 * 1024 * 1024;
/// Nejvíc bodů trasy poslaných do stránky.
const MAX_POINTS: usize = 1500;


static MANIFEST: Manifest = Manifest {
    id: ID,
    name: peaka_core::tr!("Mapa trasy"),
    description: peaka_core::tr!("Mapa trasy v detailu aktivity. Podklady OpenStreetMap (Peaka je stahuje a drží v mezipaměti) nebo Mapy.com (přes Peaku, s API klíčem); prohlížeč s cizím serverem nemluví."),
    version: 1,
    capabilities: &[Capability::View],
    config: &[
        ConfigField {
            key: "provider",
            label: peaka_core::tr!("Mapové podklady (osm, seznam = Mapy.com; google připravujeme)"),
            env: "MAP_PROVIDER",
            secret: false,
            required: true,
            default: Some("osm"),
        },
        ConfigField {
            key: "tile_url",
            label: peaka_core::tr!("Adresa dlaždic OSM ({z}/{x}/{y})"),
            env: "MAP_TILE_URL",
            secret: false,
            required: true,
            default: Some(OSM_TILES),
        },
        ConfigField {
            key: "mapy_key",
            label: peaka_core::tr!("API klíč Mapy.com (pro podklady seznam)"),
            env: "MAPY_API_KEY",
            secret: true,
            required: false,
            default: None,
        },
        ConfigField {
            key: "mapy_set",
            label: peaka_core::tr!("Mapová sada Mapy.com (outdoor, basic, winter, aerial)"),
            env: "MAPY_MAPSET",
            secret: false,
            required: false,
            default: Some("outdoor"),
        },
    ],
    permissions: &["activity-map:read"],
    nav: &[],
    default_enabled: true,
};

pub struct ActivityMap {
    http: reqwest::Client,
    /// Nejvýš 2 souběžná stahování z dlaždicového serveru.
    gate: Arc<Semaphore>,
}

impl ActivityMap {
    pub fn new() -> Result<Self> {
        Ok(ActivityMap {
            http: reqwest::Client::builder().user_agent(USER_AGENT).timeout(Duration::from_secs(15)).build()?,
            gate: Arc::new(Semaphore::new(2)),
        })
    }
}

/// Kontrola adresy dlaždic: http(s) a všechny tři zástupné značky.
pub fn check_tile_url(url: &str) -> Result<()> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        bail!(peaka_core::tr!("adresa dlaždic musí začínat https:// nebo http://"));
    }
    for p in ["{z}", "{x}", "{y}"] {
        if !url.contains(p) {
            bail!(peaka_core::trf!("adresa dlaždic musí obsahovat {p}"));
        }
    }
    Ok(())
}

/// Platná dlaždice: zoom 0–19, x i y v rozsahu 0..2^z.
pub fn valid_tile(z: u32, x: u32, y: u32) -> bool {
    z <= MAX_ZOOM && x < (1 << z) && y < (1 << z)
}

/// Soubor dlaždice v mezipaměti; složka podle otisku adresy, ať se různé servery nemíchají.
pub fn tile_path(cache: &Path, url: &str, z: u32, x: u32, y: u32) -> PathBuf {
    let h = Sha256::digest(url.as_bytes());
    let key: String = h.iter().take(6).map(|b| format!("{b:02x}")).collect();
    cache.join(key).join(z.to_string()).join(x.to_string()).join(format!("{y}.png"))
}

fn fresh(path: &Path) -> bool {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < FRESH)
}

/// Dlaždice z mezipaměti, jinak ze serveru (a uloží se). Když server nejde, vrátí i prošlou z mezipaměti.
pub async fn tile(http: &reqwest::Client, gate: &Semaphore, cache: &Path, url: &str, z: u32, x: u32, y: u32) -> Result<Vec<u8>> {
    let path = tile_path(cache, url, z, x, y);
    if fresh(&path) {
        return Ok(std::fs::read(&path)?);
    }
    let src = url.replace("{z}", &z.to_string()).replace("{x}", &x.to_string()).replace("{y}", &y.to_string());
    let fetched: Result<Vec<u8>> = async {
        let _permit = gate.acquire().await?;
        let r = http.get(&src).send().await?;
        if !r.status().is_success() {
            bail!(peaka_core::trf!("dlaždicový server vrátil {stav}", stav = r.status()));
        }
        let ct = r.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
        if !ct.starts_with("image/") {
            bail!(peaka_core::trf!("dlaždicový server nevrátil obrázek ({ct})"));
        }
        let b = r.bytes().await?;
        if b.len() > MAX_TILE_BYTES {
            bail!(peaka_core::tr!("dlaždice je moc velká"));
        }
        Ok(b.to_vec())
    }
    .await;
    match fetched {
        Ok(b) => {
            let dir = path.parent().context(peaka_core::tr!("cesta dlaždice"))?;
            std::fs::create_dir_all(dir)?;
            let tmp = dir.join(format!(".{y}.{}.tmp", std::process::id()));
            std::fs::write(&tmp, &b)?;
            std::fs::rename(&tmp, &path)?;
            Ok(b)
        }
        Err(_) if path.exists() => Ok(std::fs::read(&path)?),
        Err(e) => Err(e),
    }
}

/// Adresa dlaždice Mapy.com (s klíčem; nikdy ji nevypisovat do chyb ani logu).
pub fn mapy_url(base: &str, set: &str, key: &str, z: u32, x: u32, y: u32) -> String {
    format!("{base}/v1/maptiles/{set}/256/{z}/{x}/{y}?apikey={key}")
}

/// Obrázek ze serveru dlaždic (bez mezipaměti na disku): data a typ. Chyba neobsahuje adresu (je v ní klíč).
pub async fn fetch_image(http: &reqwest::Client, gate: &Semaphore, src: &str) -> Result<(Vec<u8>, String)> {
    let _permit = gate.acquire().await?;
    let r = http.get(src).send().await.map_err(|e| if e.is_timeout() { anyhow::anyhow!(peaka_core::tr!("server map neodpověděl včas")) } else { anyhow::anyhow!(peaka_core::tr!("server map neodpověděl")) })?;
    if !r.status().is_success() {
        bail!(peaka_core::trf!("server map vrátil {stav}", stav = r.status()));
    }
    let ct = r.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    if !ct.starts_with("image/") {
        bail!(peaka_core::tr!("server map nevrátil obrázek"));
    }
    let b = r.bytes().await.map_err(|_| anyhow::anyhow!(peaka_core::tr!("přenos dlaždice se přerušil")))?;
    if b.len() > MAX_TILE_BYTES {
        bail!(peaka_core::tr!("dlaždice je moc velká"));
    }
    Ok((b.to_vec(), ct))
}

/// Body trasy z časové řady: platné souřadnice (bez 0,0), zúžené na nejvýš `MAX_POINTS`.
pub fn route(lat: &[Option<f64>], lon: &[Option<f64>]) -> Vec<(f64, f64)> {
    let pts: Vec<(f64, f64)> = lat
        .iter()
        .zip(lon)
        .filter_map(|(a, b)| Some((a.filter(|v| v.is_finite())?, b.filter(|v| v.is_finite())?)))
        .filter(|(a, b)| a.abs() <= 90.0 && b.abs() <= 180.0 && !(*a == 0.0 && *b == 0.0))
        .collect();
    if pts.len() <= MAX_POINTS {
        return pts;
    }
    let step = pts.len().div_ceil(MAX_POINTS);
    let mut out: Vec<(f64, f64)> = pts.iter().step_by(step).copied().collect();
    if out.last() != pts.last() {
        out.push(*pts.last().unwrap());
    }
    out
}

#[derive(Clone)]
struct Ctx {
    rt: Arc<Runtime>,
    http: reqwest::Client,
    gate: Arc<Semaphore>,
    mapy_base: String,
}

/// Logo Mapy.com (povinné u jejich podkladů) přes Peaku, ať prohlížeč nemluví s cizím serverem.
/// Logo se nemění, drží se v mezipaměti na disku.
async fn logo_route(State(c): State<Ctx>) -> Response {
    let path = c.rt.store.dir().join("cache").join(ID).join("mapy-logo.svg");
    let svg = |b: Vec<u8>| ([(header::CONTENT_TYPE, "image/svg+xml"), (header::CACHE_CONTROL, "private, max-age=604800")], b).into_response();
    if let Ok(b) = std::fs::read(&path) {
        return svg(b);
    }
    match fetch_image(&c.http, &c.gate, &format!("{}{MAPY_LOGO}", c.mapy_base)).await {
        Ok((b, _)) => {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir).and_then(|_| std::fs::write(&path, &b));
            }
            svg(b)
        }
        Err(e) => (StatusCode::BAD_GATEWAY, peaka_core::trf!("logo Mapy.com se nepodařilo načíst: {e:#}")).into_response(),
    }
}

async fn tile_route(State(c): State<Ctx>, UrlPath((z, x, y)): UrlPath<(u32, u32, u32)>) -> Response {
    if !valid_tile(z, x, y) {
        return (StatusCode::NOT_FOUND, peaka_core::tr!("neplatná dlaždice")).into_response();
    }
    let cfg = c.rt.config(ID);
    if cfg.get("provider") == Some("seznam") {
        let (set, key) = (cfg.get("mapy_set").unwrap_or("outdoor"), cfg.get("mapy_key").unwrap_or(""));
        return match fetch_image(&c.http, &c.gate, &mapy_url(&c.mapy_base, set, key, z, x, y)).await {
            Ok((b, ct)) => ([(header::CONTENT_TYPE, ct), (header::CACHE_CONTROL, "private, max-age=86400".to_string())], b).into_response(),
            Err(e) => (StatusCode::BAD_GATEWAY, peaka_core::trf!("dlaždici Mapy.com se nepodařilo načíst: {e:#}")).into_response(),
        };
    }
    let url = c.rt.config(ID).get("tile_url").unwrap_or(OSM_TILES).to_string();
    let cache = c.rt.store.dir().join("cache").join(ID);
    match tile(&c.http, &c.gate, &cache, &url, z, x, y).await {
        Ok(b) => ([(header::CONTENT_TYPE, "image/png"), (header::CACHE_CONTROL, "private, max-age=86400")], b).into_response(),
        Err(e) => (StatusCode::BAD_GATEWAY, peaka_core::trf!("dlaždici se nepodařilo načíst: {e:#}")).into_response(),
    }
}

impl Module for ActivityMap {
    fn manifest(&self) -> &'static Manifest {
        &MANIFEST
    }

    fn check(&self, cfg: &ModuleConfig) -> Result<()> {
        match cfg.get("provider").unwrap_or("osm") {
            "osm" => {}
            "seznam" => {
                if cfg.get("mapy_key").is_none_or(|k| k.trim().is_empty()) {
                    bail!(peaka_core::tr!("podklady Mapy.com potřebují API klíč (MAPY_API_KEY)"));
                }
                let set = cfg.get("mapy_set").unwrap_or("outdoor");
                if !MAPY_SETS.contains(&set) {
                    bail!(peaka_core::trf!("neznámá mapová sada Mapy.com {set} ({sady})", sady = MAPY_SETS.join(", ")));
                }
                return Ok(());
            }
            "google" => bail!(peaka_core::tr!("podklady Google ještě nejsou hotové (#59)")),
            p => bail!(peaka_core::trf!("neznámý poskytovatel map {p} (osm, seznam, google)")),
        }
        check_tile_url(cfg.get("tile_url").unwrap_or(OSM_TILES))
    }

    fn router(&self, rt: Arc<Runtime>) -> Option<Router> {
        let ctx = Ctx { rt, http: self.http.clone(), gate: self.gate.clone(), mapy_base: MAPY_BASE.to_string() };
        Some(
            Router::new()
                .route("/dlazdice/{z}/{x}/{y}", get(tile_route))
                .route("/logo", get(logo_route))
                .with_state(ctx),
        )
    }

    /// Webová aplikace kreslí trasu z časové řady jádra; modul dodá jen dlaždice (přes vlastní mezipaměť,
    /// prohlížeč tak nikdy nemluví s cizím serverem) a atribuci.
    fn activity_data(&self, rt: &Runtime, activity_id: &str) -> Option<serde_json::Value> {
        let st = rt.store.read_stream(activity_id).ok()??;
        if route(&col_f64(&st, "lat"), &col_f64(&st, "lon")).len() < 2 {
            return None;
        }
        let cfg = rt.config(ID);
        let tiles = format!("/m/{ID}/dlazdice/{{z}}/{{x}}/{{y}}");
        if cfg.get("provider") == Some("seznam") {
            return Some(serde_json::json!({
                "tiles": tiles,
                "attribution": "<a href=\"https://mapy.com/\" target=\"_blank\" rel=\"noopener\">© Seznam.cz a.s. a další</a>",
                "max_zoom": MAX_ZOOM,
                "logo": { "src": format!("/m/{ID}/logo"), "href": "https://mapy.com/", "alt": "Mapy.com" },
            }));
        }
        let url = cfg.get("tile_url").unwrap_or(OSM_TILES).to_string();
        let attribution = if url == OSM_TILES { "© přispěvatelé OpenStreetMap" } else { "mapové podklady: vlastní server" };
        Some(serde_json::json!({ "tiles": tiles, "attribution": attribution, "max_zoom": MAX_ZOOM }))
    }

}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("peaka-map-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn dlazdice_a_adresa() {
        assert!(valid_tile(0, 0, 0) && valid_tile(19, 524_287, 1));
        assert!(!valid_tile(20, 0, 0) && !valid_tile(2, 4, 0) && !valid_tile(2, 0, 4));
        assert!(check_tile_url(OSM_TILES).is_ok());
        assert!(check_tile_url("ftp://x/{z}/{x}/{y}").is_err());
        assert!(check_tile_url("https://x/{z}/{x}").is_err());
        let a = tile_path(Path::new("/c"), OSM_TILES, 3, 4, 5);
        assert!(a.ends_with("3/4/5.png"));
        assert_ne!(a, tile_path(Path::new("/c"), "https://jiny/{z}/{x}/{y}", 3, 4, 5), "servery se nemíchají");
    }

    #[test]
    fn nastaveni_poskytovatele() {
        let m = ActivityMap::new().unwrap();
        let cfg = |p: &str| {
            let stored = std::collections::BTreeMap::from([("provider".to_string(), p.to_string())]);
            ModuleConfig::resolve(&MANIFEST, Some(&stored), &|_| None)
        };
        assert!(m.check(&cfg("osm")).is_ok());
        assert!(m.check(&cfg("seznam")).unwrap_err().to_string().contains("API klíč"));
        let seznam = |set: &str| {
            let stored = std::collections::BTreeMap::from([("provider".to_string(), "seznam".to_string()), ("mapy_set".to_string(), set.to_string())]);
            // tajný klíč jen z env, nikdy z uloženého nastavení
            ModuleConfig::resolve(&MANIFEST, Some(&stored), &|k| (k == "MAPY_API_KEY").then(|| "klic-test".to_string()))
        };
        assert!(m.check(&seznam("outdoor")).is_ok());
        assert!(m.check(&seznam("aerial")).is_ok());
        assert!(m.check(&seznam("letecka")).is_err());
        assert!(m.check(&cfg("google")).unwrap_err().to_string().contains("#59"));
        assert!(m.check(&cfg("bing")).is_err());
    }

    #[test]
    fn trasa() {
        let lat = vec![Some(50.0), None, Some(0.0), Some(50.1), Some(95.0), Some(f64::NAN)];
        let lon = vec![Some(14.0), Some(14.0), Some(0.0), Some(14.1), Some(14.0), Some(14.0)];
        assert_eq!(route(&lat, &lon), vec![(50.0, 14.0), (50.1, 14.1)]);
        let many: Vec<Option<f64>> = (0..4000).map(|i| Some(50.0 + i as f64 * 1e-5)).collect();
        let r = route(&many, &vec![Some(14.0); 4000]);
        assert!(r.len() <= MAX_POINTS + 1);
        assert_eq!(r.last().unwrap().0, 50.0 + 3999.0 * 1e-5, "konec trasy zůstane");
    }

    #[tokio::test]
    async fn dlazdice_pres_mezipamet() {
        static HITS: AtomicUsize = AtomicUsize::new(0);
        let app = Router::new()
            .route(
                "/{z}/{x}/{y}",
                get(|UrlPath((z, _, _)): UrlPath<(u32, u32, String)>| async move {
                    HITS.fetch_add(1, Ordering::SeqCst);
                    if z == 7 {
                        return (StatusCode::OK, [(header::CONTENT_TYPE, "text/html")], b"<html>".to_vec());
                    }
                    (StatusCode::OK, [(header::CONTENT_TYPE, "image/png")], b"PNGDATA".to_vec())
                }),
            )
            .route("/chyba/{z}/{x}/{y}", get(|| async { StatusCode::SERVICE_UNAVAILABLE }));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });

        let m = ActivityMap::new().unwrap();
        let cache = tmp("cache");
        let url = format!("http://{addr}/{{z}}/{{x}}/{{y}}.png");
        let b = tile(&m.http, &m.gate, &cache, &url, 3, 1, 2).await.unwrap();
        assert_eq!(b, b"PNGDATA");
        let b = tile(&m.http, &m.gate, &cache, &url, 3, 1, 2).await.unwrap();
        assert_eq!(b, b"PNGDATA");
        assert_eq!(HITS.load(Ordering::SeqCst), 1, "druhé zobrazení z mezipaměti");
        assert!(tile(&m.http, &m.gate, &cache, &url, 7, 1, 2).await.is_err(), "ne-obrázek se neuloží");
        assert!(!tile_path(&cache, &url, 7, 1, 2).exists());

        // nedostupný server: prošlá dlaždice z mezipaměti, jinak chyba
        let bad = format!("http://{addr}/chyba/{{z}}/{{x}}/{{y}}");
        assert!(tile(&m.http, &m.gate, &cache, &bad, 3, 1, 2).await.is_err());
        let p = tile_path(&cache, &bad, 3, 1, 2);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, b"STARA").unwrap();
        let old = std::fs::File::options().write(true).open(&p).unwrap();
        old.set_modified(SystemTime::now() - FRESH - Duration::from_secs(60)).unwrap();
        assert_eq!(tile(&m.http, &m.gate, &cache, &bad, 3, 1, 2).await.unwrap(), b"STARA");
        let _ = std::fs::remove_dir_all(&cache);
    }

    #[tokio::test]
    async fn dlazdice_mapy_com() {
        let app = Router::new().route(
            "/v1/maptiles/{set}/256/{z}/{x}/{y}",
            get(|UrlPath((set, z, _, _)): UrlPath<(String, u32, u32, u32)>, axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>| async move {
                if q.get("apikey").map(String::as_str) != Some("tajny-klic") {
                    return (StatusCode::UNAUTHORIZED, [(header::CONTENT_TYPE, "text/plain")], b"no".to_vec());
                }
                let ct = if set == "aerial" { "image/jpeg" } else { "image/png" };
                (StatusCode::OK, [(header::CONTENT_TYPE, ct)], format!("{set}-{z}").into_bytes())
            }),
        );
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let m = ActivityMap::new().unwrap();
        let (b, ct) = fetch_image(&m.http, &m.gate, &mapy_url(&base, "aerial", "tajny-klic", 5, 1, 2)).await.unwrap();
        assert_eq!((b.as_slice(), ct.as_str()), (b"aerial-5".as_slice(), "image/jpeg"));
        let e = fetch_image(&m.http, &m.gate, &mapy_url(&base, "outdoor", "spatny-klic", 5, 1, 2)).await.unwrap_err().to_string();
        assert!(e.contains("401") && !e.contains("spatny-klic"), "chyba nesmí prozradit klíč: {e}");
        let e = fetch_image(&m.http, &m.gate, &mapy_url("http://127.0.0.1:1", "outdoor", "tajny-klic", 5, 1, 2)).await.unwrap_err().to_string();
        assert!(!e.contains("tajny-klic"), "{e}");
    }

    #[test]
    fn data_mapy_z_casove_rady() {
        use polars::prelude::*;
        use peaka_core::store::Store;
        let d = tmp("panel");
        let store = Store::open(&d).unwrap();
        let id = "garmin-bridge:5";
        let df = df!("athlete_id" => [1i64, 1, 1], "activity_id" => [id, id, id], "t" => [0.0, 5.0, 10.0],
                     "lat" => [Some(50.0), Some(50.001), None], "lon" => [Some(14.0), Some(14.001), Some(14.0)])
        .unwrap();
        store.write_stream(id, df).unwrap();
        let rt = Runtime::with_env(store, vec![Arc::new(ActivityMap::new().unwrap())], Box::new(|_| None)).unwrap();
        let m = ActivityMap::new().unwrap();
        let v = m.activity_data(&rt, id).expect("trasa má dva body");
        assert!(v.get("tiles").is_some(), "{v}");
        assert!(m.activity_data(&rt, "garmin-bridge:neni").is_none());
        assert!(v.get("logo").is_none(), "OSM bez loga");
        // Mapy.com: logo a autorství, klíč se do stránky nedostane
        drop(rt);
        let store = Store::open(&d).unwrap();
        let env = |k: &str| match k {
            "MAP_PROVIDER" => Some("seznam".to_string()),
            "MAPY_API_KEY" => Some("tajny-klic".to_string()),
            _ => None,
        };
        let rt = Runtime::with_env(store, vec![Arc::new(ActivityMap::new().unwrap())], Box::new(env)).unwrap();
        let v = m.activity_data(&rt, id).unwrap();
        assert_eq!(v["logo"]["src"], "/m/activity-map/logo");
        assert!(v["attribution"].as_str().unwrap().contains("Seznam.cz"));
        assert!(!v.to_string().contains("tajny-klic"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
