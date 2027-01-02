//! Katalog hotových jídel (#349): svíčková, guláš, řízek, pizza… jako receptury ze surovin.
//!
//! Česká ani jiná otevřená databáze restauračních jídel s hodnotami neexistuje (Kalorické tabulky nemají
//! veřejné API, NutriDatabáze obsahuje hlavně suroviny). Katalog proto nese jen typické složení porce
//! (suroviny a gramy, kuchařská znalost, ne cizí data) a hodnoty spočítá Peaka ze surovin ve vlastní databázi
//! (typicky naimportované z NutriDatabáze, #369, nebo převzaté z Open Food Facts a USDA). Návrh surovin
//! dostane uživatel ke kontrole: ke každé surovině až 5 kandidátů z vlastní databáze, jinou najde hledáním.
//! Varianty (počet knedlíků, příloha, velikost) mění gramy surovin; uložené jídlo je receptura
//! (`kind = recipe`, `source = catalog`, `external_id` = id šablony), takže se příště jen zapíše.
use crate::{
    food::{self, Food, Ingredient, Nutrients, Portion, Variant},
    runtime::Runtime,
};
use anyhow::{anyhow, bail, Result};
use axum::{
    extract::{Path as UrlPath, State},
    http::StatusCode,
    response::{IntoResponse, Json, Response},
    routing, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::Arc;

pub const SOURCE_CATALOG: &str = "catalog";
/// surovina s hodnotami odhadnutými modelem u jídla z fotky nebo popisu (#390)
pub const SOURCE_AI: &str = "ai";

/// Surovina šablony: dotazy do vlastní databáze (zkouší se postupně, všechna slova bez diakritiky),
/// anglický název pro hledání v USDA a popisek.
pub struct Part {
    pub label: &'static str,
    pub cs: &'static [&'static str],
    pub en: &'static str,
}

pub struct Template {
    pub id: &'static str,
    pub name: &'static str,
    pub parts: &'static [Part],
    /// varianty: název a gramy ke každé surovině (0 = ve variantě není); první je výchozí
    pub variants: &'static [(&'static str, &'static [f64])],
}

macro_rules! p {
    ($label:expr, [$($q:literal),*], $en:literal) => {
        Part { label: $label, cs: &[$($q),*], en: $en }
    };
}

/// Typické porce české kuchyně (restaurace, jídelna). Gramy syrových surovin, přílohy hotové.
pub static CATALOG: &[Template] = &[
    Template {
        id: "svickova",
        name: crate::tr!("Svíčková na smetaně s knedlíkem"),
        parts: &[
            p!(
                crate::tr!("hovězí maso"),
                ["hovezi svickova", "maso hovezi"],
                "beef, round"
            ),
            p!(
                crate::tr!("smetana ke šlehání"),
                ["smetana slehani", "smetana"],
                "cream, heavy"
            ),
            p!(crate::tr!("mrkev"), ["mrkev"], "carrots, raw"),
            p!(
                crate::tr!("celer"),
                ["celer bulvovy", "celer"],
                "celeriac, raw"
            ),
            p!(
                crate::tr!("petržel kořen"),
                ["petrzel koren", "petrzel"],
                "parsnips, raw"
            ),
            p!(crate::tr!("cibule"), ["cibule"], "onions, raw"),
            p!(crate::tr!("máslo"), ["maslo"], "butter, salted"),
            p!(
                crate::tr!("hladká mouka"),
                ["mouka psenicna hladka", "mouka psenicna", "mouka"],
                "wheat flour, white"
            ),
            p!(
                crate::tr!("cukr"),
                ["cukr repny", "cukr"],
                "sugars, granulated"
            ),
            p!(crate::tr!("brusinky"), ["brusink"], "cranberry sauce"),
            p!(
                crate::tr!("houskový knedlík"),
                ["knedlik houskovy", "knedlik"],
                "bread, white"
            ),
        ],
        variants: &[
            (
                "4 knedlíky",
                &[
                    120.0, 50.0, 40.0, 20.0, 20.0, 20.0, 10.0, 10.0, 5.0, 20.0, 160.0,
                ],
            ),
            (
                "6 knedlíků",
                &[
                    120.0, 50.0, 40.0, 20.0, 20.0, 20.0, 10.0, 10.0, 5.0, 20.0, 240.0,
                ],
            ),
            (
                "8 knedlíků",
                &[
                    120.0, 50.0, 40.0, 20.0, 20.0, 20.0, 10.0, 10.0, 5.0, 20.0, 320.0,
                ],
            ),
        ],
    },
    Template {
        id: "gulas",
        name: crate::tr!("Hovězí guláš s knedlíkem"),
        parts: &[
            p!(
                crate::tr!("hovězí plec"),
                ["hovezi plec", "maso hovezi"],
                "beef, chuck"
            ),
            p!(crate::tr!("cibule"), ["cibule"], "onions, raw"),
            p!(crate::tr!("sádlo"), ["sadlo veprove", "sadlo"], "lard"),
            p!(
                crate::tr!("rajčatový protlak"),
                ["protlak rajcat", "protlak"],
                "tomato paste"
            ),
            p!(
                crate::tr!("hladká mouka"),
                ["mouka psenicna hladka", "mouka psenicna", "mouka"],
                "wheat flour, white"
            ),
            p!(
                crate::tr!("mletá paprika"),
                ["paprika mleta", "paprika sladka"],
                "spices, paprika"
            ),
            p!(
                crate::tr!("houskový knedlík"),
                ["knedlik houskovy", "knedlik"],
                "bread, white"
            ),
            p!(
                crate::tr!("chléb"),
                ["chleb psenicno", "chleb"],
                "bread, rye"
            ),
        ],
        variants: &[
            (
                "4 knedlíky",
                &[150.0, 80.0, 15.0, 15.0, 10.0, 5.0, 160.0, 0.0],
            ),
            (
                "6 knedlíků",
                &[150.0, 80.0, 15.0, 15.0, 10.0, 5.0, 240.0, 0.0],
            ),
            (
                "s chlebem",
                &[150.0, 80.0, 15.0, 15.0, 10.0, 5.0, 0.0, 100.0],
            ),
        ],
    },
    Template {
        id: "koprovka",
        name: crate::tr!("Koprová omáčka s hovězím a knedlíkem"),
        parts: &[
            p!(
                crate::tr!("hovězí maso"),
                ["hovezi plec", "maso hovezi"],
                "beef, chuck"
            ),
            p!(
                crate::tr!("mléko"),
                ["mleko polotucne", "mleko"],
                "milk, reduced fat"
            ),
            p!(
                crate::tr!("smetana ke šlehání"),
                ["smetana slehani", "smetana"],
                "cream, heavy"
            ),
            p!(crate::tr!("máslo"), ["maslo"], "butter, salted"),
            p!(
                crate::tr!("hladká mouka"),
                ["mouka psenicna hladka", "mouka psenicna", "mouka"],
                "wheat flour, white"
            ),
            p!(crate::tr!("kopr"), ["kopr"], "dill weed, fresh"),
            p!(
                crate::tr!("cukr"),
                ["cukr repny", "cukr"],
                "sugars, granulated"
            ),
            p!(
                crate::tr!("houskový knedlík"),
                ["knedlik houskovy", "knedlik"],
                "bread, white"
            ),
            p!(
                crate::tr!("vejce"),
                ["vejce slepici", "vejce"],
                "egg, whole, boiled"
            ),
            p!(
                crate::tr!("brambory vařené"),
                ["brambory varene", "brambory"],
                "potatoes, boiled"
            ),
        ],
        variants: &[
            (
                "s hovězím a knedlíkem",
                &[100.0, 150.0, 30.0, 10.0, 15.0, 5.0, 3.0, 160.0, 0.0, 0.0],
            ),
            (
                "s vejcem a bramborem",
                &[0.0, 150.0, 30.0, 10.0, 15.0, 5.0, 3.0, 0.0, 100.0, 250.0],
            ),
        ],
    },
    Template {
        id: "rajska",
        name: crate::tr!("Rajská omáčka s hovězím a knedlíkem"),
        parts: &[
            p!(
                crate::tr!("hovězí maso"),
                ["hovezi plec", "maso hovezi"],
                "beef, chuck"
            ),
            p!(
                crate::tr!("rajčatový protlak"),
                ["protlak rajcat", "protlak"],
                "tomato paste"
            ),
            p!(crate::tr!("rajčata"), ["rajcata"], "tomatoes, red, raw"),
            p!(crate::tr!("mrkev"), ["mrkev"], "carrots, raw"),
            p!(crate::tr!("cibule"), ["cibule"], "onions, raw"),
            p!(crate::tr!("máslo"), ["maslo"], "butter, salted"),
            p!(
                crate::tr!("hladká mouka"),
                ["mouka psenicna hladka", "mouka psenicna", "mouka"],
                "wheat flour, white"
            ),
            p!(
                crate::tr!("cukr"),
                ["cukr repny", "cukr"],
                "sugars, granulated"
            ),
            p!(
                crate::tr!("houskový knedlík"),
                ["knedlik houskovy", "knedlik"],
                "bread, white"
            ),
        ],
        variants: &[
            (
                "4 knedlíky",
                &[100.0, 50.0, 100.0, 30.0, 20.0, 10.0, 15.0, 15.0, 160.0],
            ),
            (
                "6 knedlíků",
                &[100.0, 50.0, 100.0, 30.0, 20.0, 10.0, 15.0, 15.0, 240.0],
            ),
        ],
    },
    Template {
        id: "vepro-knedlo-zelo",
        name: crate::tr!("Vepřo knedlo zelo"),
        parts: &[
            p!(
                crate::tr!("vepřová plec"),
                ["veprove plec", "maso veprove"],
                "pork, shoulder"
            ),
            p!(crate::tr!("sádlo"), ["sadlo veprove", "sadlo"], "lard"),
            p!(crate::tr!("cibule"), ["cibule"], "onions, raw"),
            p!(
                crate::tr!("zelí"),
                ["zeli kysane", "zeli hlavkove bile", "zeli"],
                "sauerkraut"
            ),
            p!(
                crate::tr!("cukr"),
                ["cukr repny", "cukr"],
                "sugars, granulated"
            ),
            p!(
                crate::tr!("hladká mouka"),
                ["mouka psenicna hladka", "mouka psenicna", "mouka"],
                "wheat flour, white"
            ),
            p!(
                crate::tr!("houskový knedlík"),
                ["knedlik houskovy", "knedlik"],
                "bread, white"
            ),
            p!(
                crate::tr!("bramborový knedlík"),
                ["knedlik bramborovy"],
                "potatoes, boiled"
            ),
        ],
        variants: &[
            (
                "houskový knedlík, 4 ks",
                &[150.0, 10.0, 20.0, 150.0, 5.0, 5.0, 160.0, 0.0],
            ),
            (
                "houskový knedlík, 6 ks",
                &[150.0, 10.0, 20.0, 150.0, 5.0, 5.0, 240.0, 0.0],
            ),
            (
                "bramborový knedlík",
                &[150.0, 10.0, 20.0, 150.0, 5.0, 5.0, 0.0, 200.0],
            ),
        ],
    },
    Template {
        id: "rizek",
        name: crate::tr!("Vepřový řízek s přílohou"),
        parts: &[
            p!(
                crate::tr!("vepřová kýta"),
                ["veprove kyta", "maso veprove"],
                "pork, leg"
            ),
            p!(
                crate::tr!("vejce"),
                ["vejce slepici", "vejce"],
                "egg, whole, raw"
            ),
            p!(
                crate::tr!("hladká mouka"),
                ["mouka psenicna hladka", "mouka psenicna", "mouka"],
                "wheat flour, white"
            ),
            p!(crate::tr!("strouhanka"), ["strouhank"], "bread crumbs, dry"),
            p!(
                crate::tr!("olej (vsáknutý)"),
                ["olej repkovy", "olej slunecnic", "olej"],
                "oil, canola"
            ),
            p!(
                crate::tr!("brambory vařené"),
                ["brambory varene", "brambory"],
                "potatoes, boiled"
            ),
            p!(crate::tr!("majonéza"), ["majonez", "tatarsk"], "mayonnaise"),
            p!(
                crate::tr!("okurka sterilovaná"),
                ["okurk steril", "okurk"],
                "pickles, cucumber"
            ),
            p!(crate::tr!("máslo"), ["maslo"], "butter, salted"),
            p!(
                crate::tr!("hranolky"),
                ["hranolky"],
                "potatoes, french fried"
            ),
        ],
        variants: &[
            (
                "s bramborovým salátem",
                &[130.0, 20.0, 15.0, 30.0, 15.0, 200.0, 40.0, 20.0, 0.0, 0.0],
            ),
            (
                "s vařenými brambory",
                &[130.0, 20.0, 15.0, 30.0, 15.0, 250.0, 0.0, 0.0, 10.0, 0.0],
            ),
            (
                "s hranolky",
                &[130.0, 20.0, 15.0, 30.0, 15.0, 0.0, 0.0, 0.0, 0.0, 150.0],
            ),
        ],
    },
    Template {
        id: "smazak",
        name: crate::tr!("Smažený sýr s přílohou a tatarkou"),
        parts: &[
            p!(crate::tr!("eidam"), ["eidam 30", "eidam"], "cheese, edam"),
            p!(
                crate::tr!("vejce"),
                ["vejce slepici", "vejce"],
                "egg, whole, raw"
            ),
            p!(
                crate::tr!("hladká mouka"),
                ["mouka psenicna hladka", "mouka psenicna", "mouka"],
                "wheat flour, white"
            ),
            p!(crate::tr!("strouhanka"), ["strouhank"], "bread crumbs, dry"),
            p!(
                crate::tr!("olej (vsáknutý)"),
                ["olej repkovy", "olej slunecnic", "olej"],
                "oil, canola"
            ),
            p!(
                crate::tr!("tatarská omáčka"),
                ["tatarsk", "majonez"],
                "tartar sauce"
            ),
            p!(
                crate::tr!("hranolky"),
                ["hranolky"],
                "potatoes, french fried"
            ),
            p!(
                crate::tr!("brambory vařené"),
                ["brambory varene", "brambory"],
                "potatoes, boiled"
            ),
        ],
        variants: &[
            (
                "s hranolky",
                &[120.0, 20.0, 15.0, 30.0, 20.0, 50.0, 150.0, 0.0],
            ),
            (
                "s vařenými brambory",
                &[120.0, 20.0, 15.0, 30.0, 20.0, 50.0, 0.0, 250.0],
            ),
        ],
    },
    Template {
        id: "pizza-margherita",
        name: crate::tr!("Pizza margherita (32 cm)"),
        parts: &[
            p!(
                crate::tr!("hladká mouka"),
                ["mouka psenicna hladka", "mouka psenicna", "mouka"],
                "wheat flour, white"
            ),
            p!(
                crate::tr!("olivový olej"),
                ["olej olivovy", "olej"],
                "oil, olive"
            ),
            p!(
                crate::tr!("rajčata (omáčka)"),
                ["rajcata", "protlak rajcat"],
                "tomatoes, canned"
            ),
            p!(
                crate::tr!("mozzarella"),
                ["mozzarel", "syr mozzarel"],
                "cheese, mozzarella, whole milk"
            ),
        ],
        variants: &[
            ("celá", &[180.0, 10.0, 80.0, 125.0]),
            ("polovina", &[90.0, 5.0, 40.0, 62.5]),
        ],
    },
    Template {
        id: "burger",
        name: crate::tr!("Hovězí burger"),
        parts: &[
            p!(
                crate::tr!("hovězí mleté"),
                ["hovezi mlet", "maso hovezi mlet", "maso hovezi"],
                "beef, ground, 80% lean"
            ),
            p!(
                crate::tr!("bulka"),
                ["bulka hamburger", "bulka", "rohlik"],
                "rolls, hamburger"
            ),
            p!(
                crate::tr!("sýr čedar"),
                ["cedar", "eidam"],
                "cheese, cheddar"
            ),
            p!(crate::tr!("slanina"), ["slanin"], "bacon, cooked"),
            p!(crate::tr!("rajče"), ["rajcata"], "tomatoes, red, raw"),
            p!(
                crate::tr!("salát"),
                ["salat hlavkovy", "salat"],
                "lettuce, raw"
            ),
            p!(
                crate::tr!("burger omáčka"),
                ["majonez", "tatarsk"],
                "mayonnaise"
            ),
            p!(
                crate::tr!("hranolky"),
                ["hranolky"],
                "potatoes, french fried"
            ),
        ],
        variants: &[
            (
                "s hranolky",
                &[150.0, 80.0, 20.0, 20.0, 30.0, 10.0, 20.0, 150.0],
            ),
            (
                "bez hranolků",
                &[150.0, 80.0, 20.0, 20.0, 30.0, 10.0, 20.0, 0.0],
            ),
        ],
    },
    Template {
        id: "spagety-bolonske",
        name: crate::tr!("Špagety po boloňsku"),
        parts: &[
            p!(
                crate::tr!("špagety (suché)"),
                ["testoviny spagety nevajecne", "spagety", "testoviny"],
                "spaghetti, dry"
            ),
            p!(
                crate::tr!("hovězí mleté"),
                ["hovezi mlet", "maso hovezi mlet", "maso hovezi"],
                "beef, ground, 85% lean"
            ),
            p!(
                crate::tr!("rajčata (omáčka)"),
                ["rajcata", "protlak rajcat"],
                "tomatoes, canned"
            ),
            p!(crate::tr!("cibule"), ["cibule"], "onions, raw"),
            p!(
                crate::tr!("olivový olej"),
                ["olej olivovy", "olej"],
                "oil, olive"
            ),
            p!(
                crate::tr!("parmazán"),
                ["parmaz", "syr tvrdy"],
                "cheese, parmesan, hard"
            ),
        ],
        variants: &[
            ("běžná porce", &[100.0, 100.0, 100.0, 30.0, 10.0, 10.0]),
            ("velká porce", &[150.0, 120.0, 120.0, 30.0, 10.0, 10.0]),
        ],
    },
    Template {
        id: "kure-s-ryzi",
        name: crate::tr!("Kuřecí prsa s rýží"),
        parts: &[
            p!(
                crate::tr!("kuřecí prsa"),
                ["kureci prsa", "maso kureci prsni", "maso kureci"],
                "chicken, breast, raw"
            ),
            p!(
                crate::tr!("olej"),
                ["olej repkovy", "olej slunecnic", "olej"],
                "oil, canola"
            ),
            p!(
                crate::tr!("rýže (suchá)"),
                ["ryze loupana", "ryze"],
                "rice, white, long-grain, raw"
            ),
            p!(crate::tr!("máslo"), ["maslo"], "butter, salted"),
        ],
        variants: &[
            ("běžná porce", &[150.0, 10.0, 80.0, 5.0]),
            ("velká porce", &[200.0, 10.0, 120.0, 5.0]),
        ],
    },
    Template {
        id: "palacinky",
        name: crate::tr!("Palačinky s džemem"),
        parts: &[
            p!(
                crate::tr!("hladká mouka"),
                ["mouka psenicna hladka", "mouka psenicna", "mouka"],
                "wheat flour, white"
            ),
            p!(
                crate::tr!("mléko"),
                ["mleko polotucne", "mleko"],
                "milk, reduced fat"
            ),
            p!(
                crate::tr!("vejce"),
                ["vejce slepici", "vejce"],
                "egg, whole, raw"
            ),
            p!(
                crate::tr!("olej"),
                ["olej repkovy", "olej slunecnic", "olej"],
                "oil, canola"
            ),
            p!(
                crate::tr!("džem"),
                ["dzem", "marmelad"],
                "jams and preserves"
            ),
            p!(
                crate::tr!("moučkový cukr"),
                ["cukr mouc", "cukr"],
                "sugars, powdered"
            ),
        ],
        variants: &[
            ("2 palačinky", &[60.0, 150.0, 50.0, 10.0, 40.0, 5.0]),
            ("3 palačinky", &[90.0, 225.0, 75.0, 15.0, 60.0, 8.0]),
        ],
    },
    Template {
        id: "bramboraky",
        name: crate::tr!("Bramboráky"),
        parts: &[
            p!(
                crate::tr!("brambory"),
                ["brambory zimni", "brambory"],
                "potatoes, raw"
            ),
            p!(
                crate::tr!("hladká mouka"),
                ["mouka psenicna hladka", "mouka psenicna", "mouka"],
                "wheat flour, white"
            ),
            p!(
                crate::tr!("vejce"),
                ["vejce slepici", "vejce"],
                "egg, whole, raw"
            ),
            p!(
                crate::tr!("olej (vsáknutý)"),
                ["olej repkovy", "olej slunecnic", "olej"],
                "oil, canola"
            ),
        ],
        variants: &[
            ("3 kusy", &[300.0, 40.0, 25.0, 40.0]),
            ("2 kusy", &[200.0, 27.0, 17.0, 27.0]),
        ],
    },
];

pub fn template(id: &str) -> Option<&'static Template> {
    CATALOG.iter().find(|t| t.id == id)
}

// ---------- návrh ----------

#[derive(Serialize, Debug)]
pub struct DraftPart {
    pub label: String,
    /// dotaz pro hledání jiné suroviny
    pub query: String,
    pub en: String,
    /// kandidáti z vlastní databáze, nejlepší první; prázdné = uživatel musí najít sám
    pub candidates: Vec<Food>,
    /// jen u návrhu přes AI (#390): surovina s odhadem hodnot od modelu, neuložená
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ai: Option<Food>,
    /// předvybrat odhad AI: v databázi nic není, nebo nejlepší shoda energií odhadu vůbec neodpovídá
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub prefer_ai: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct DraftVariant {
    pub name: String,
    /// gramy ke každé surovině v pořadí `parts`
    pub g: Vec<f64>,
}

#[derive(Serialize, Debug)]
pub struct Draft {
    pub template: String,
    pub name: String,
    pub parts: Vec<DraftPart>,
    pub variants: Vec<DraftVariant>,
    /// už uložené jídlo z této šablony
    pub saved: Option<String>,
}

/// Kandidáti pro surovinu: postupně dotazy, jen potraviny (ne jídla), bez zdvojení, nejvýš 5.
pub fn candidates(foods: &[Food], queries: &[&str]) -> Vec<Food> {
    let plain: Vec<Food> = foods.iter().filter(|f| f.kind == "food").cloned().collect();
    let mut out: Vec<Food> = vec![];
    for q in queries {
        for f in food::search(&plain, q, 5) {
            if out.len() < 5 && !out.iter().any(|x| x.id == f.id) {
                out.push(f);
            }
        }
    }
    out
}

pub fn draft(foods: &[Food], t: &Template) -> Draft {
    let parts = t
        .parts
        .iter()
        .map(|p| DraftPart {
            label: p.label.to_string(),
            query: p.cs.first().copied().unwrap_or(p.label).to_string(),
            en: p.en.to_string(),
            candidates: candidates(foods, p.cs),
            ai: None,
            prefer_ai: false,
        })
        .collect();
    let saved = foods
        .iter()
        .find(|f| f.source == SOURCE_CATALOG && f.external_id == t.id)
        .map(|f| f.id.clone());
    Draft {
        template: t.id.into(),
        name: t.name.into(),
        parts,
        variants: t
            .variants
            .iter()
            .map(|(n, g)| DraftVariant {
                name: n.to_string(),
                g: g.to_vec(),
            })
            .collect(),
        saved,
    }
}

// ---------- návrh přes AI ----------

/// Surovina z návrhu modelu: popisek, dotaz do vlastní databáze (česky), anglický název pro USDA, gramy.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct AiPart {
    pub label: String,
    pub query: String,
    pub en: String,
    pub g: f64,
    /// odhad hodnot suroviny na 100 g od modelu (#390); po kontrole jen kcal, bílkoviny, sacharidy, tuky, vláknina
    #[serde(default)]
    pub per100: Option<Nutrients>,
}

/// Návrh jídla od modelu (#349): složení a odhad hodnot surovin (#390).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct AiDish {
    pub name: String,
    pub parts: Vec<AiPart>,
    /// další varianty (velikost, příloha): gramy ke každé surovině, 0 = ve variantě není
    #[serde(default)]
    pub variants: Vec<DraftVariant>,
    /// otázky k ověření, hlavně na skryté tuky (olej, máslo, omáčka) u fotky (#350)
    #[serde(default)]
    pub questions: Vec<String>,
    /// jídlo z katalogu, kterému fotka nebo popis odpovídá (id šablony), a nejbližší varianta (#350)
    #[serde(default)]
    pub catalog: String,
    #[serde(default)]
    pub variant: String,
}

/// Jídlo z katalogu pro model: id, název a varianty (#350).
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct CatalogHint {
    pub id: String,
    pub name: String,
    pub variants: Vec<String>,
}

/// Dotaz na návrh: popis, nejvýš 2 fotky (`data:image/…;base64,…`, neukládají se) a katalog k přiřazení.
#[derive(Clone, Debug, Default)]
pub struct DishAsk {
    pub text: String,
    pub images: Vec<String>,
    pub catalog: Vec<CatalogHint>,
}

pub fn catalog_hints() -> Vec<CatalogHint> {
    CATALOG.iter().map(|t| CatalogHint { id: t.id.into(), name: t.name.into(), variants: t.variants.iter().map(|v| v.0.to_string()).collect() }).collect()
}

pub const AI_TEXT_MAX: usize = 300;

fn clean(s: &str, max: usize) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").chars().filter(|c| !c.is_control()).take(max).collect()
}

/// Odpověď modelu je nedůvěryhodná: ořezat texty, gramy do rozsahu, nejvýš 20 surovin a 4 varianty.
/// Výchozí varianta „porce“ = gramy surovin.
pub fn check_ai(d: AiDish) -> Result<AiDish> {
    let name = clean(&d.name, 200);
    let mut keep = vec![];
    let mut parts = vec![];
    for p in d.parts.into_iter().take(20) {
        let label = clean(&p.label, 60);
        let ok = !label.is_empty() && p.g.is_finite() && (1.0..=2000.0).contains(&p.g);
        keep.push(ok);
        if ok {
            let query = clean(&p.query, 60);
            parts.push(AiPart { query: if query.is_empty() { label.clone() } else { query }, en: clean(&p.en, 80), g: (p.g * 10.0).round() / 10.0, per100: p.per100.and_then(ai_per100), label });
        }
    }
    if name.is_empty() || parts.is_empty() {
        bail!(crate::tr!("model jídlo nerozložil na suroviny, zkus ho popsat jinak"));
    }
    let mut variants = vec![DraftVariant { name: crate::tr!("porce").to_string(), g: parts.iter().map(|p| p.g).collect() }];
    for v in d.variants.into_iter().take(4) {
        let vname = clean(&v.name, 60);
        let g: Vec<f64> = v.g.iter().zip(&keep).filter(|(_, k)| **k).map(|(g, _)| if g.is_finite() { (g.clamp(0.0, 2000.0) * 10.0).round() / 10.0 } else { 0.0 }).collect();
        let dup = variants.iter().any(|x| x.name.to_lowercase() == vname.to_lowercase());
        if !vname.is_empty() && !dup && v.g.len() == keep.len() && g.iter().any(|x| *x > 0.0) {
            variants.push(DraftVariant { name: vname, g });
        }
    }
    let questions = d.questions.iter().map(|q| clean(q, 160)).filter(|q| !q.is_empty()).take(3).collect();
    // přiřazení ke katalogu jen na existující šablonu a variantu
    let (catalog, variant) = match template(d.catalog.trim()) {
        Some(t) => (t.id.to_string(), t.variants.iter().find(|v| v.0 == d.variant.trim()).map_or(t.variants[0].0, |v| v.0).to_string()),
        None => (String::new(), String::new()),
    };
    Ok(AiDish { name, parts, variants, questions, catalog, variant })
}

/// Odhad hodnot suroviny od modelu (#390): jen úplný (kcal, bílkoviny, sacharidy, tuky), v rozsazích
/// na 100 g a s energií, která sedí na makroživiny; jinak žádný (surovinu pak uživatel najde v databázi).
pub fn ai_per100(n: Nutrients) -> Option<Nutrients> {
    let r = |v: Option<f64>, max: f64| v.filter(|x| x.is_finite() && (0.0..=max).contains(x)).map(|x| (x * 10.0).round() / 10.0);
    let out = Nutrients {
        kcal: Some(r(n.kcal, 900.0)?),
        protein: Some(r(n.protein, 100.0)?),
        carbs: Some(r(n.carbs, 100.0)?),
        fat: Some(r(n.fat, 100.0)?),
        fiber: r(n.fiber, 100.0),
        ..Default::default()
    };
    food::check(&out).is_empty().then_some(out)
}

/// Neuložená surovina z odhadu AI; id ve zdroji `ai` z názvu a hodnot, takže stejný odhad se nezdvojí
/// a jiný odhad stejné suroviny nepřepíše hodnoty v už uložených jídlech.
pub fn ai_food(label: &str, n: &Nutrients) -> Food {
    use sha2::{Digest, Sha256};
    let key = format!("{}|{:?}", label.to_lowercase(), n.get());
    let id: String = Sha256::digest(key.as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect();
    Food { source: SOURCE_AI.into(), external_id: id, kind: "food".into(), name: label.to_string(), per100: *n, ..Default::default() }
}

/// Shoda z databáze je pro surovinu nepoužitelná, když se energií liší od odhadu AI o víc než 35 % (a 40 kcal).
fn far_off(f: &Food, ai: &Nutrients) -> bool {
    match (f.per100.kcal, ai.kcal) {
        (Some(a), Some(b)) => (a - b).abs() > (0.35 * a.max(b)).max(40.0),
        _ => true,
    }
}

/// Odpověď na návrh přes AI: návrh pro editor, otázky k ověření a případná shoda s katalogem.
#[derive(Serialize, Debug)]
pub struct AiDraft {
    #[serde(flatten)]
    pub draft: Draft,
    pub questions: Vec<String>,
    /// `{template, name, variant, saved}` když jídlo odpovídá šabloně katalogu
    pub matched: Option<serde_json::Value>,
}

/// Návrh pro editor z odpovědi modelu: kandidáti z vlastní databáze podle dotazu, jinak podle popisku, a odhad AI.
pub fn draft_ai(foods: &[Food], d: &AiDish) -> Draft {
    let parts = d
        .parts
        .iter()
        .map(|p| {
            let candidates = candidates(foods, &[p.query.as_str(), p.label.as_str()]);
            let ai = p.per100.as_ref().map(|n| ai_food(&p.label, n));
            let prefer_ai = p.per100.as_ref().is_some_and(|n| candidates.first().is_none_or(|c| far_off(c, n)));
            DraftPart { label: p.label.clone(), query: p.query.clone(), en: p.en.clone(), candidates, ai, prefer_ai }
        })
        .collect();
    Draft { template: String::new(), name: d.name.clone(), parts, variants: d.variants.clone(), saved: None }
}

pub fn ai_draft(foods: &[Food], d: &AiDish) -> AiDraft {
    let matched = template(&d.catalog).map(|t| {
        let saved = foods.iter().find(|f| f.source == SOURCE_CATALOG && f.external_id == t.id).map(|f| f.id.clone());
        json!({ "template": t.id, "name": t.name, "variant": d.variant, "saved": saved })
    });
    AiDraft { draft: draft_ai(foods, d), questions: d.questions.clone(), matched }
}

fn drafter(rt: &Runtime) -> Option<Arc<dyn crate::module::Module>> {
    rt.modules()
        .iter()
        .find(|m| m.manifest().capabilities.contains(&crate::module::Capability::DishDrafter) && rt.is_enabled(m.manifest().id) && m.dish_ready(rt))
        .cloned()
}

// ---------- uložení ----------

#[derive(Deserialize, Debug)]
pub struct DishPart {
    /// potravina z vlastní databáze (id), nebo výsledek z externí databáze, který se teď uloží;
    /// chybí jen u suroviny, kterou žádná varianta nepoužívá
    #[serde(default)]
    pub food: Option<Food>,
}

#[derive(Deserialize, Debug)]
pub struct DishIn {
    #[serde(default)]
    pub template: String,
    pub name: String,
    pub parts: Vec<DishPart>,
    pub variants: Vec<DraftVariant>,
}

/// Uloží jídlo z návrhu: převezme vybrané suroviny z externích databází a vytvoří recepturu s variantami.
pub fn save_dish(rt: &Runtime, d: DishIn) -> Result<Food> {
    let name = d.name.trim();
    if name.is_empty() || name.chars().count() > 200 {
        bail!(crate::tr!("jídlo potřebuje název do 200 znaků"));
    }
    if d.parts.is_empty() || d.parts.len() > 30 {
        bail!(crate::tr!("jídlo potřebuje 1 až 30 surovin"));
    }
    if d.variants.is_empty() || d.variants.len() > 8 {
        bail!(crate::tr!("jídlo potřebuje 1 až 8 variant"));
    }
    if d.variants.iter().any(|v| {
        v.g.len() != d.parts.len()
            || v.g
                .iter()
                .any(|g| !g.is_finite() || *g < 0.0 || *g > 10_000.0)
    }) {
        bail!(crate::tr!("gramy variant neodpovídají surovinám"));
    }
    if !d.template.is_empty() && template(&d.template).is_none() {
        bail!(crate::tr!("neznámé jídlo z katalogu"));
    }
    // jen suroviny, které některá varianta opravdu používá
    let used: Vec<bool> = (0..d.parts.len())
        .map(|i| d.variants.iter().any(|v| v.g[i] > 0.0))
        .collect();
    let existing = food::load(rt)?;
    let mut ids = vec![String::new(); d.parts.len()];
    for (i, p) in d.parts.into_iter().enumerate() {
        if !used[i] {
            continue;
        }
        let Some(f) = p.food else {
            bail!(crate::tr!("vyber potravinu ke všem použitým surovinám"))
        };
        ids[i] = match existing.iter().find(|x| !f.id.is_empty() && x.id == f.id) {
            Some(x) if x.kind == "food" => x.id.clone(),
            Some(_) => bail!(crate::tr!("surovina musí být potravina, ne jídlo")),
            None if f.id.is_empty()
                && !f.source.is_empty()
                && f.source != food::SOURCE_OWN
                && !f.external_id.is_empty() =>
            {
                food::save(
                    rt,
                    Food {
                        kind: "food".into(),
                        ..f
                    },
                )?
                .id
            }
            None => bail!(crate::trf!("surovina {id} není v databázi", id = f.id)),
        };
    }
    let ingredients = |g: &[f64]| -> Vec<Ingredient> {
        g.iter()
            .zip(&ids)
            .filter(|(g, _)| **g > 0.0)
            .map(|(g, id)| Ingredient {
                food_id: id.clone(),
                g: *g,
                name: String::new(),
            })
            .collect()
    };
    let base = ingredients(&d.variants[0].g);
    if base.is_empty() {
        bail!(crate::tr!("výchozí varianta nemá žádnou surovinu"));
    }
    let total: f64 = base.iter().map(|i| i.g).sum();
    let variants: Vec<Variant> = d
        .variants
        .iter()
        .map(|v| Variant {
            name: v.name.trim().to_string(),
            ingredients: ingredients(&v.g),
            ..Default::default()
        })
        .collect();
    let (source, external_id) = if d.template.is_empty() {
        (String::new(), String::new())
    } else {
        (SOURCE_CATALOG.to_string(), d.template.clone())
    };
    // stejné jídlo z katalogu se přepíše (zachová id i historii zápisů)
    let id = existing
        .iter()
        .find(|x| !external_id.is_empty() && x.source == source && x.external_id == external_id)
        .map(|x| x.id.clone())
        .unwrap_or_default();
    let recipe = Food {
        id,
        source,
        external_id,
        kind: "recipe".into(),
        name: name.chars().take(200).collect(),
        portions: vec![Portion {
            name: crate::tr!("porce").to_string(),
            g: (total * 10.0).round() / 10.0,
        }],
        ingredients: base,
        variants,
        ..Default::default()
    };
    let saved = food::save(rt, recipe)?;
    crate::audit::audit("dish-save", &saved.id);
    Ok(saved)
}

// ---------- API ----------

#[derive(Serialize)]
struct CatalogItem {
    id: &'static str,
    name: &'static str,
    variants: Vec<&'static str>,
    saved: Option<String>,
}

async fn list_route(State(rt): State<Arc<Runtime>>) -> Response {
    let foods = match food::load(&rt) {
        Ok(f) => f,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")).into_response(),
    };
    let items: Vec<CatalogItem> = CATALOG
        .iter()
        .map(|t| CatalogItem {
            id: t.id,
            name: t.name,
            variants: t.variants.iter().map(|v| v.0).collect(),
            saved: foods
                .iter()
                .find(|f| f.source == SOURCE_CATALOG && f.external_id == t.id)
                .map(|f| f.id.clone()),
        })
        .collect();
    Json(json!({ "items": items, "ai": drafter(&rt).is_some() })).into_response()
}

#[derive(Deserialize)]
struct AiIn {
    #[serde(default)]
    text: String,
    /// fotky jídla (#350), nejvýš 2
    #[serde(default)]
    images: Vec<String>,
}

async fn ai_route(State(rt): State<Arc<Runtime>>, Json(i): Json<AiIn>) -> Response {
    let text = clean(&i.text, AI_TEXT_MAX + 1);
    let n = text.chars().count();
    // s fotkou stačí i prázdná poznámka
    if n > AI_TEXT_MAX || (i.images.is_empty() && n < 3) {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": crate::tr!("popiš jídlo 3 až 300 znaky") }))).into_response();
    }
    if !i.images.is_empty() {
        if let Err(e) = food::check_images(&i.images) {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error": e.to_string() }))).into_response();
        }
    }
    let Some(m) = drafter(&rt) else {
        return (StatusCode::CONFLICT, Json(json!({ "error": crate::tr!("návrh receptury není k dispozici") }))).into_response();
    };
    let ask = DishAsk { text, images: i.images, catalog: catalog_hints() };
    let d = match m.dish_draft(rt.clone(), ask).await.and_then(check_ai) {
        Ok(d) => d,
        Err(e) => return (StatusCode::BAD_GATEWAY, Json(json!({ "error": e.to_string() }))).into_response(),
    };
    match food::load(&rt) {
        Ok(foods) => Json(ai_draft(&foods, &d)).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")).into_response(),
    }
}

async fn draft_route(State(rt): State<Arc<Runtime>>, UrlPath(id): UrlPath<String>) -> Response {
    let Some(t) = template(&id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": crate::tr!("neznámé jídlo z katalogu") })),
        )
            .into_response();
    };
    match food::load(&rt) {
        Ok(foods) => Json(draft(&foods, t)).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")).into_response(),
    }
}

async fn save_route(State(rt): State<Arc<Runtime>>, Json(d): Json<DishIn>) -> Response {
    match save_dish(&rt, d) {
        Ok(f) => (StatusCode::CREATED, Json(f)).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

pub fn router(rt: Arc<Runtime>) -> Router {
    Router::new()
        .route(
            "/api/v1/jidlo/hotovky",
            routing::get(list_route).post(save_route),
        )
        .route(
            "/api/v1/jidlo/hotovky/navrh-ai",
            routing::post(ai_route).layer(axum::extract::DefaultBodyLimit::max(food::LABEL_MAX_IMAGES * food::LABEL_MAX_IMAGE + 4096)),
        )
        .route(
            "/api/v1/jidlo/hotovky/{id}/navrh",
            routing::get(draft_route),
        )
        .with_state(rt)
}

/// Kontrola šablon (i v testu): gramy ke každé surovině, výchozí varianta neprázdná.
pub fn check_catalog() -> Result<()> {
    for t in CATALOG {
        if t.variants.is_empty() {
            return Err(anyhow!("{}: bez variant", t.id));
        }
        for (n, g) in t.variants {
            if g.len() != t.parts.len() {
                return Err(anyhow!(
                    "{} / {n}: {} gramů na {} surovin",
                    t.id,
                    g.len(),
                    t.parts.len()
                ));
            }
        }
        if t.variants[0].1.iter().all(|g| *g <= 0.0) {
            return Err(anyhow!("{}: prázdná výchozí varianta", t.id));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{food::Nutrients, store::Store};

    fn rt(name: &str) -> Arc<Runtime> {
        let dir = std::env::temp_dir().join(format!("peaka-dishes-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Runtime::new(Store::open(&dir).unwrap(), vec![]).unwrap()
    }

    fn n(kcal: f64, p: f64, c: f64, f: f64) -> Nutrients {
        Nutrients {
            kcal: Some(kcal),
            protein: Some(p),
            carbs: Some(c),
            fat: Some(f),
            ..Default::default()
        }
    }

    #[test]
    fn katalog_je_v_poradku() {
        check_catalog().unwrap();
        let mut ids: Vec<&str> = CATALOG.iter().map(|t| t.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), CATALOG.len(), "id šablon se neopakují");
    }

    #[test]
    fn navrh_a_ulozeni_s_variantami() {
        let rt = rt("save");
        // syntetické suroviny (vymyšlené hodnoty) v tvaru importu z databáze
        let mk = |ext: &str, name: &str, nn: Nutrients| {
            food::save(
                &rt,
                Food {
                    source: "test-db".into(),
                    external_id: ext.into(),
                    kind: "food".into(),
                    name: name.into(),
                    per100: nn,
                    ..Default::default()
                },
            )
            .unwrap()
        };
        let maso = mk("1", "Maso hovězí, svíčková", n(150.0, 21.0, 0.0, 7.0));
        let knedlik = mk(
            "2",
            "Knedlík houskový, modelová receptura",
            n(230.0, 7.0, 46.0, 1.5),
        );
        let _knedlik2 = mk("3", "Knedlík houskový, trh", n(240.0, 7.0, 48.0, 2.0));
        let t = template("svickova").unwrap();
        let foods = food::load(&rt).unwrap();
        let d = draft(&foods, t);
        assert_eq!(d.parts.len(), t.parts.len());
        assert_eq!(d.parts[0].candidates[0].id, maso.id);
        let kn = d
            .parts
            .iter()
            .find(|p| p.label == "houskový knedlík")
            .unwrap();
        assert_eq!(kn.candidates.len(), 2);
        assert!(d
            .parts
            .iter()
            .find(|p| p.label == "brusinky")
            .unwrap()
            .candidates
            .is_empty());
        // jen maso a knedlík, ostatní suroviny 0 g; třetí surovina z externí databáze (zatím neuložená)
        let ext = Food {
            source: "test-ext".into(),
            external_id: "77".into(),
            kind: "food".into(),
            name: "Cream, heavy".into(),
            per100: n(340.0, 2.8, 2.8, 36.0),
            ..Default::default()
        };
        let pick = |i: usize| -> DishPart {
            DishPart {
                food: match i {
                    0 => Some(maso.clone()),
                    1 => Some(ext.clone()),
                    10 => Some(knedlik.clone()),
                    _ => None,
                },
            }
        };
        let g = |kn: f64| -> Vec<f64> {
            (0..t.parts.len())
                .map(|i| match i {
                    0 => 120.0,
                    1 => 50.0,
                    10 => kn,
                    _ => 0.0,
                })
                .collect()
        };
        let dish = DishIn {
            template: "svickova".into(),
            name: "Svíčková".into(),
            parts: (0..t.parts.len()).map(pick).collect(),
            variants: vec![
                DraftVariant {
                    name: "4 knedlíky".into(),
                    g: g(160.0),
                },
                DraftVariant {
                    name: "6 knedlíků".into(),
                    g: g(240.0),
                },
            ],
        };
        let f = save_dish(&rt, dish).unwrap();
        assert_eq!(
            (f.id.as_str(), f.kind.as_str(), f.ingredients.len()),
            ("catalog:svickova", "recipe", 3)
        );
        assert_eq!(f.portions[0].g, 330.0);
        // hodnoty ze surovin: 120 g masa + 50 g smetany + 160 g knedlíku
        let kcal = (150.0 * 1.2 + 340.0 * 0.5 + 230.0 * 1.6) / 330.0 * 100.0;
        assert!(
            (f.per100.kcal.unwrap() - kcal).abs() < 0.2,
            "{:?} vs {kcal}",
            f.per100.kcal
        );
        // externí surovina se uložila
        assert!(food::load(&rt)
            .unwrap()
            .iter()
            .any(|x| x.id == "test-ext:77"));
        // varianty: hmotnost, hodnoty a glykemická nálož (knedlík GI 75, smetana GI 39)
        assert_eq!(
            f.variants
                .iter()
                .map(|v| (v.name.as_str(), v.g))
                .collect::<Vec<_>>(),
            [("4 knedlíky", 330.0), ("6 knedlíků", 410.0)]
        );
        let gl4 = f.variants[0].gl.unwrap() * 330.0 / 100.0;
        assert!(
            (gl4 - (73.6 * 0.75 + 1.4 * 0.39)).abs() < 0.6,
            "GL porce {gl4}"
        );
        assert!(f.variants[1].gl.unwrap() > f.variants[0].gl.unwrap());
        // zápis varianty: celá porce, název s variantou, GL zapsaného množství
        let e = food::entry(
            &food::EntryIn {
                date: "2026-12-01".into(),
                meal: "lunch".into(),
                food_id: f.id.clone(),
                variant: "6 knedlíků".into(),
                ..Default::default()
            },
            &f,
            None,
        )
        .unwrap();
        assert_eq!(
            (e.grams, e.name.as_str(), e.portion.as_str()),
            (410.0, "Svíčková (6 knedlíků)", "6 knedlíků")
        );
        let kcal6 = 150.0 * 1.2 + 340.0 * 0.5 + 230.0 * 2.4;
        assert!((e.n.kcal.unwrap() - kcal6).abs() < 1.0);
        assert!(e.gl.unwrap() > 80.0 && e.gl.unwrap() < 86.0, "{:?}", e.gl);
        let half = food::entry(
            &food::EntryIn {
                date: "2026-12-01".into(),
                meal: "lunch".into(),
                food_id: f.id.clone(),
                variant: "4 knedlíky".into(),
                count: Some(0.5),
                ..Default::default()
            },
            &f,
            None,
        )
        .unwrap();
        assert_eq!(
            (half.grams, half.portion.as_str()),
            (165.0, "0,5 × 4 knedlíky")
        );
        assert!(food::entry(
            &food::EntryIn {
                date: "2026-12-01".into(),
                meal: "lunch".into(),
                food_id: f.id.clone(),
                variant: "nic".into(),
                ..Default::default()
            },
            &f,
            None
        )
        .is_err());
        // uložit znovu = přepsat stejné jídlo
        let again = DishIn {
            template: "svickova".into(),
            name: "Svíčková na smetaně".into(),
            parts: (0..t.parts.len()).map(pick).collect(),
            variants: vec![DraftVariant {
                name: "4 knedlíky".into(),
                g: g(160.0),
            }],
        };
        let f2 = save_dish(&rt, again).unwrap();
        assert_eq!(
            (f2.id.as_str(), f2.name.as_str(), f2.variants.len()),
            ("catalog:svickova", "Svíčková na smetaně", 1)
        );
        assert_eq!(
            food::load(&rt)
                .unwrap()
                .iter()
                .filter(|x| x.kind == "recipe")
                .count(),
            1
        );
        // chyby: nepoužitá neexistující surovina nevadí, použitá ano; špatný počet gramů
        let bad = DishIn {
            template: String::new(),
            name: "X".into(),
            parts: vec![DishPart {
                food: Some(Food {
                    id: "nic".into(),
                    ..Default::default()
                }),
            }],
            variants: vec![DraftVariant {
                name: "a".into(),
                g: vec![100.0],
            }],
        };
        assert!(save_dish(&rt, bad).is_err());
        let bad = DishIn {
            template: String::new(),
            name: "X".into(),
            parts: vec![DishPart {
                food: Some(maso.clone()),
            }],
            variants: vec![DraftVariant {
                name: "a".into(),
                g: vec![100.0, 5.0],
            }],
        };
        assert!(save_dish(&rt, bad).is_err());
        // vlastní jídlo bez šablony
        let own = DishIn {
            template: String::new(),
            name: "Maso s knedlíkem".into(),
            parts: vec![
                DishPart {
                    food: Some(maso.clone()),
                },
                DishPart {
                    food: Some(knedlik.clone()),
                },
            ],
            variants: vec![DraftVariant {
                name: "porce".into(),
                g: vec![100.0, 100.0],
            }],
        };
        let o = save_dish(&rt, own).unwrap();
        assert!(o.id.starts_with("own:") && o.source == "own");
    }

    #[test]
    fn navrh_ai_se_zkontroluje() {
        let p = |label: &str, q: &str, g: f64| AiPart { label: label.into(), query: q.into(), en: "x".into(), g, per100: None };
        let d = AiDish {
            name: "  Kuřecí   nudlová polévka ".into(),
            parts: vec![p("kuřecí maso", "kureci maso", 60.0), p("nudle", "", 40.0), p("voda", "voda", 5000.0), p("", "nic", 10.0), p("mrkev", "mrkev", 30.0)],
            variants: vec![
                DraftVariant { name: "velký talíř".into(), g: vec![90.0, 60.0, 0.0, 5.0, 45.0] },
                DraftVariant { name: "porce".into(), g: vec![1.0; 5] },
                DraftVariant { name: "špatná".into(), g: vec![1.0] },
                DraftVariant { name: "prázdná".into(), g: vec![0.0; 5] },
            ],
            ..Default::default()
        };
        let c = check_ai(d).unwrap();
        assert_eq!(c.name, "Kuřecí nudlová polévka");
        // voda nad 2 kg a surovina bez popisku pryč, prázdný dotaz = popisek
        assert_eq!(c.parts.iter().map(|p| (p.label.as_str(), p.query.as_str())).collect::<Vec<_>>(), [("kuřecí maso", "kureci maso"), ("nudle", "nudle"), ("mrkev", "mrkev")]);
        assert_eq!(c.variants.len(), 2, "výchozí porce a velký talíř; duplicitní, špatná a prázdná pryč");
        assert_eq!((c.variants[0].name.as_str(), c.variants[0].g.clone()), ("porce", vec![60.0, 40.0, 30.0]));
        assert_eq!(c.variants[1].g, vec![90.0, 60.0, 45.0]);
        assert!(check_ai(AiDish { name: "X".into(), parts: vec![p("voda", "voda", 0.0)], ..Default::default() }).is_err());
        // otázky a katalog: jen existující šablona, neznámá varianta = první
        let q = |catalog: &str, variant: &str| {
            check_ai(AiDish { name: "Svíčková".into(), parts: vec![p("maso", "maso", 100.0)], questions: vec!["  Kolik omáčky? ".into(), "".into(), "a".into(), "b".into(), "c".into()], catalog: catalog.into(), variant: variant.into(), ..Default::default() }).unwrap()
        };
        let c1 = q("svickova", "6 knedlíků");
        assert_eq!((c1.questions.len(), c1.questions[0].as_str(), c1.catalog.as_str(), c1.variant.as_str()), (3, "Kolik omáčky?", "svickova", "6 knedlíků"));
        assert_eq!(q("svickova", "12 knedlíků").variant, "4 knedlíky");
        assert_eq!((q("nic", "x").catalog.as_str(), q("nic", "x").variant.as_str()), ("", ""));
        // kandidáti podle dotazu, jinak podle popisku
        let foods = vec![
            Food { id: "a".into(), kind: "food".into(), name: "Maso kuřecí prsní".into(), ..Default::default() },
            Food { id: "b".into(), kind: "food".into(), name: "Nudle vaječné".into(), ..Default::default() },
            Food { id: "r".into(), kind: "recipe".into(), name: "Nudle s mákem".into(), ..Default::default() },
        ];
        let dr = draft_ai(&foods, &c);
        assert_eq!((dr.template.as_str(), dr.parts[0].candidates[0].id.as_str()), ("", "a"));
        assert_eq!(dr.parts[1].candidates.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["b"], "jídla ne");
        assert!(dr.parts[2].candidates.is_empty());
        assert!(dr.parts.iter().all(|p| p.ai.is_none() && !p.prefer_ai), "bez odhadu AI nic");
    }

    #[test]
    fn odhad_hodnot_od_ai() {
        let n = |k: f64, p: f64, c: f64, f: f64| Nutrients { kcal: Some(k), protein: Some(p), carbs: Some(c), fat: Some(f), sugar: Some(3.0), ..Default::default() };
        // pizza těsto: 4·9 + 4·48 + 9·4 = 264
        let ok = ai_per100(n(265.04, 9.0, 48.0, 4.0)).unwrap();
        assert_eq!((ok.kcal, ok.sugar), (Some(265.0), None), "zaokrouhlí, cukry se neberou");
        assert!(ai_per100(n(500.0, 9.0, 48.0, 4.0)).is_none(), "energie nesedí");
        assert!(ai_per100(n(950.0, 0.0, 0.0, 105.0)).is_none(), "mimo rozsah");
        assert!(ai_per100(Nutrients { kcal: Some(100.0), ..Default::default() }).is_none(), "neúplné");
        assert!(ai_per100(n(f64::NAN, 1.0, 1.0, 1.0)).is_none());
        let a = ai_food("BBQ omáčka", &ok);
        assert_eq!((a.source.as_str(), a.kind.as_str(), a.name.as_str(), a.external_id.len()), ("ai", "food", "BBQ omáčka", 16));
        assert_eq!(a.external_id, ai_food("bbq omáčka", &ok).external_id, "stejný odhad = stejné id");
        assert_ne!(a.external_id, ai_food("BBQ omáčka", &n(120.0, 1.0, 29.0, 0.0)).external_id);
        // předvýběr: databáze nic nemá, nebo shoda energií vůbec nesedí
        let part = |label: &str, per100: Option<Nutrients>| AiPart { label: label.into(), query: label.into(), en: String::new(), g: 100.0, per100 };
        let foods = vec![
            Food { id: "m".into(), kind: "food".into(), name: "Mozzarella".into(), per100: n(280.0, 22.0, 2.0, 20.0), ..Default::default() },
            Food { id: "o".into(), kind: "food".into(), name: "Omáčka sojová".into(), per100: n(60.0, 8.0, 6.0, 0.0), ..Default::default() },
        ];
        let d = AiDish { name: "Pizza".into(), parts: vec![part("mozzarella", Some(n(255.0, 18.0, 3.0, 19.0))), part("omáčka", ai_per100(n(120.0, 1.0, 29.0, 0.0))), part("těsto", Some(ok)), part("olivy", None)], ..Default::default() };
        let dr = draft_ai(&foods, &d);
        assert_eq!(dr.parts.iter().map(|p| (p.ai.is_some(), p.prefer_ai)).collect::<Vec<_>>(), [(true, false), (true, true), (true, true), (false, false)]);
        let j = serde_json::to_value(&dr.parts[3]).unwrap();
        assert!(j.get("ai").is_none() && j.get("prefer_ai").is_none());
    }
}
