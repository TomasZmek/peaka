//! Rozhraní modulu (docs/BLUEPRINT.md kap. 4). Jádro zná jen tento trait, ne konkrétní moduly.
use crate::{
    jobs::{BoxFuture, Event, JobSpec},
    runtime::Runtime,
};
use axum::Router;
use std::{collections::BTreeMap, fmt, sync::Arc};

/// Co modul umí. Jádro podle schopností skládá aplikaci, ne podle jmen modulů.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capability {
    ActivitySource,
    HealthSource,
    PlanSource,
    WorkoutTarget,
    PlanTransformer,
    Mirror,
    View,
    /// Databáze potravin (#344): modul umí hledat potraviny podle názvu a čárového kódu.
    FoodSource,
    /// čte nutriční hodnoty z fotky štítku (#347)
    LabelReader,
    /// navrhne suroviny a gramy jídla podle popisu (#349)
    DishDrafter,
}

impl fmt::Display for Capability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            Capability::ActivitySource => crate::tr!("aktivity"),
            Capability::HealthSource => crate::tr!("zdraví"),
            Capability::PlanSource => crate::tr!("plán"),
            Capability::WorkoutTarget => crate::tr!("zápis tréninků"),
            Capability::PlanTransformer => crate::tr!("převod plánu"),
            Capability::Mirror => crate::tr!("zrcadlo"),
            Capability::View => crate::tr!("pohled"),
            Capability::FoodSource => crate::tr!("databáze potravin"),
            Capability::LabelReader => crate::tr!("čtení štítku"),
            Capability::DishDrafter => crate::tr!("návrh receptury"),
        };
        f.write_str(s)
    }
}

/// Položka konfigurace modulu.
#[derive(Debug)]
pub struct ConfigField {
    pub key: &'static str,
    pub label: &'static str,
    /// Proměnná prostředí. U tajné hodnoty jediný zdroj, u netajné záloha za nastavením z webu.
    pub env: &'static str,
    pub secret: bool,
    pub required: bool,
    pub default: Option<&'static str>,
}

/// Položka menu; `path` je relativní k `/m/<id>`.
#[derive(Debug)]
pub struct NavEntry {
    pub label: &'static str,
    pub path: &'static str,
    /// Kam položka patří (#194).
    pub place: NavPlace,
    /// Ikona ze sady Lucide (`trending-up`, `heart-pulse`…), kterou webová aplikace zná (`web/src/lib/icons.ts`) (#199).
    pub icon: &'static str,
}

/// Místo položky modulu v menu webové aplikace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavPlace {
    /// hlavní menu (Přehled, Aktivity, Kalendář, Závody…)
    Main,
    /// rozbalovací skupina Analýza
    Analysis,
    /// není v menu; odkaz se ukáže na stránce jádra s touto starou cestou (`/activities`, `/kalendar`, `/zavody`)
    Page(&'static str),
}

#[derive(Debug)]
pub struct Manifest {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub version: u32,
    pub capabilities: &'static [Capability],
    pub config: &'static [ConfigField],
    /// Oprávnění, která modul zavádí (kontrola přijde s řízením přístupu, #12).
    pub permissions: &'static [&'static str],
    pub nav: &'static [NavEntry],
    /// Zapnout při prvním spuštění, pokud o něm nastavení ještě nic neví.
    pub default_enabled: bool,
}

/// Konfigurace modulu po složení z nastavení, env a výchozích hodnot.
#[derive(Clone, Debug, Default)]
pub struct ModuleConfig {
    values: BTreeMap<&'static str, String>,
}

impl ModuleConfig {
    pub fn resolve(manifest: &Manifest, stored: Option<&BTreeMap<String, String>>, env: &dyn Fn(&str) -> Option<String>) -> Self {
        Self::resolve_with(manifest, stored, env, &|_| None)
    }

    /// Jako `resolve`, tajné položky navíc z úložiště sportovce (`secret(klíč)`); proměnná prostředí má přednost.
    pub fn resolve_with(
        manifest: &Manifest,
        stored: Option<&BTreeMap<String, String>>,
        env: &dyn Fn(&str) -> Option<String>,
        secret: &dyn Fn(&str) -> Option<String>,
    ) -> Self {
        let mut values = BTreeMap::new();
        for f in manifest.config {
            let v = if f.secret {
                env(f.env).filter(|v| !v.is_empty()).or_else(|| secret(f.key))
            } else {
                stored
                    .and_then(|s| s.get(f.key).cloned())
                    .filter(|v| !v.is_empty())
                    .or_else(|| env(f.env))
                    .or_else(|| f.default.map(String::from))
            };
            if let Some(v) = v.filter(|v| !v.is_empty()) {
                values.insert(f.key, v);
            }
        }
        ModuleConfig { values }
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str)
    }

    pub fn is_set(&self, key: &str) -> bool {
        self.values.contains_key(key)
    }

    /// Chybějící povinné položky (pro zobrazení a kontrolu při zapnutí).
    pub fn missing(&self, manifest: &Manifest) -> Vec<&'static str> {
        manifest.config.iter().filter(|f| f.required && !self.is_set(f.key)).map(|f| f.key).collect()
    }
}

/// Karta s jedním číslem pro přehled webové aplikace (`GET /api/v1/prehled`).
#[derive(Clone, Debug, serde::Serialize, PartialEq)]
pub struct Card {
    /// Modul, který kartu vyrobil (doplní jádro).
    pub module: &'static str,
    pub title: String,
    /// Hlavní hodnota (`1.04`, `54`, `1:50:52`); desetinné číslo s tečkou, web ho naformátuje podle jazyka.
    pub value: String,
    /// Jednotka za hodnotou (`ms`, `dní`); prázdná = žádná.
    pub unit: String,
    /// Krátký doplňující text pod hodnotou.
    pub note: String,
    /// Barva poznámky: `ok`, `warn`, `bad`, nebo prázdné (neutrální).
    pub tone: &'static str,
    /// Kam karta vede (stránka modulu); prázdné = nikam.
    pub href: String,
    /// Oprávnění potřebné k zobrazení (např. `readiness:read`).
    #[serde(skip)]
    pub permission: Option<&'static str>,
}

pub trait Module: Send + Sync + 'static {
    fn manifest(&self) -> &'static Manifest;

    /// Kontrola při zapnutí a při startu. Výchozí: všechny povinné položky jsou vyplněné.
    fn check(&self, cfg: &ModuleConfig) -> anyhow::Result<()> {
        let missing = cfg.missing(self.manifest());
        if missing.is_empty() {
            Ok(())
        } else {
            anyhow::bail!(crate::trf!("chybí nastavení: {pole}", pole = missing.join(", ")))
        }
    }

    /// Routy modulu; jádro je připojí pod `/m/<id>` a u vypnutého modulu vrací 404.
    fn router(&self, _rt: Arc<Runtime>) -> Option<Router> {
        None
    }

    /// Karty s čísly na přehled webové aplikace (volá se jen u zapnutého modulu).
    fn cards(&self, _rt: &Runtime) -> Vec<Card> {
        vec![]
    }

    /// Data modulu k detailu aktivity ve webové aplikaci (`modules.<id>` v `GET /api/v1/aktivity/{id}`);
    /// `None` = modul k aktivitě nic nemá. Volá se jen u zapnutého modulu.
    fn activity_data(&self, _rt: &Runtime, _activity_id: &str) -> Option<serde_json::Value> {
        None
    }

    /// Periodické úlohy (sync apod.); plánovač je spouští jen u zapnutého modulu.
    fn jobs(&self) -> Vec<JobSpec> {
        vec![]
    }

    /// Hledání potravin podle názvu v databázi modulu (#344, jen u `Capability::FoodSource`, zapnutého modulu).
    /// Výsledky se do vlastní databáze uloží, až když je uživatel použije.
    fn food_search(&self, _rt: Arc<Runtime>, _query: String) -> BoxFuture<anyhow::Result<Vec<crate::food::Food>>> {
        Box::pin(async { Ok(vec![]) })
    }

    /// Potravina podle čárového kódu v databázi modulu (#344); `None` = modul ji nezná.
    fn food_barcode(&self, _rt: Arc<Runtime>, _code: String) -> BoxFuture<anyhow::Result<Option<crate::food::Food>>> {
        Box::pin(async { Ok(None) })
    }

    /// Jestli modul teď umí přečíst štítek pro přihlášeného uživatele (#347, `Capability::LabelReader`),
    /// např. má nastavený server modelu.
    fn label_ready(&self, _rt: &Runtime) -> bool {
        false
    }

    /// Nutriční hodnoty z fotek štítku (`data:image/…;base64,…`, tabulka a případně přední strana). Fotky se
    /// nikam neukládají; výsledek je jen návrh, který uživatel zkontroluje.
    fn food_label(&self, _rt: Arc<Runtime>, _images: Vec<String>) -> BoxFuture<anyhow::Result<crate::food::LabelRead>> {
        Box::pin(async { Err(anyhow::anyhow!(crate::tr!("čtení štítku není k dispozici"))) })
    }

    /// Jestli modul teď umí navrhnout recepturu pro přihlášeného uživatele (#349, `Capability::DishDrafter`).
    fn dish_ready(&self, _rt: &Runtime) -> bool {
        false
    }

    /// Suroviny a gramy jedné porce jídla podle popisu („kuřecí nudlová polévka, velký talíř“) a případně fotky
    /// (#350). Jen návrh bez nutričních hodnot: ty spočítá jádro ze surovin ve vlastní databázi (`dishes::check_ai`).
    /// Fotky se nikam neukládají.
    fn dish_draft(&self, _rt: Arc<Runtime>, _ask: crate::dishes::DishAsk) -> BoxFuture<anyhow::Result<crate::dishes::AiDish>> {
        Box::pin(async { Err(anyhow::anyhow!(crate::tr!("návrh receptury není k dispozici"))) })
    }

    /// Reakce na interní událost (volá se jen u zapnutého modulu).
    fn on_event(&self, _rt: &Arc<Runtime>, _event: &Event) -> BoxFuture<()> {
        Box::pin(async {})
    }
}
