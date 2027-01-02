//! Glykemický index surovin a odhad glykemické nálože (#349).
//!
//! Hodnoty GI (glukóza = 100) jsou průměry z mezinárodních tabulek GI (Atkinson, Foster-Powell, Brand-Miller,
//! Diabetes Care 2008, tab. 1), jak je přebírá přehled Harvard Health „Glycemic index for 60+ foods“. Pro
//! potraviny, které tabulky přímo neměří (houskový knedlík, strouhanka, mouka v omáčce), se bere nejbližší
//! změřená potravina (bílý pšeničný chléb) a kategorie to říká v poznámce. GI se přiřazuje podle názvu
//! potraviny (česky i anglicky kvůli USDA); vlastní GI u potraviny má přednost.
//!
//! Glykemická nálož (GL) = využitelné sacharidy (g) × GI / 100. Je to odhad: GI se liší podle odrůdy,
//! úpravy i toho, s čím se jí (tuk a bílkoviny ho snižují), a tabulka pokrývá jen hlavní zdroje sacharidů.
use crate::watch_api::fold;

/// Kategorie tabulky GI.
#[derive(Debug, PartialEq)]
pub struct Category {
    pub id: &'static str,
    pub name: &'static str,
    pub gi: f64,
    /// Klíče hledané na začátku slova v názvu bez diakritiky; mezera na konci = celé slovo.
    pub keys: &'static [&'static str],
    /// Není změřená přímo, jde o nejbližší změřenou potravinu.
    pub proxy: bool,
}

macro_rules! c {
    ($id:literal, $name:literal, $gi:literal, [$($k:literal),* $(,)?]) => {
        Category { id: $id, name: $name, gi: $gi, keys: &[$($k),*], proxy: false }
    };
    ($id:literal, $name:literal, $gi:literal, [$($k:literal),* $(,)?], proxy) => {
        Category { id: $id, name: $name, gi: $gi, keys: &[$($k),*], proxy: true }
    };
}

/// Pořadí je důležité: konkrétnější klíče (batáty, hranolky, rýžové chlebíčky) před obecnými (brambory, rýže).
pub static TABLE: &[Category] = &[
    c!(
        "sweet-potato",
        "batáty (vařené)",
        63.0,
        ["batat", "sladke brambor", "sweet potato"]
    ),
    c!(
        "fries",
        "hranolky",
        63.0,
        ["hranolk", "french fr", "fries "]
    ),
    c!(
        "chips",
        "bramborové lupínky",
        56.0,
        ["chips", "lupinky bramb", "bramborove lupin", "potato chip"]
    ),
    c!(
        "potato-dumpling",
        "bramborový knedlík (jako vařené brambory)",
        78.0,
        ["knedlik bramb", "bramborovy knedl"],
        proxy
    ),
    c!(
        "instant-mash",
        "instantní bramborová kaše",
        87.0,
        [
            "kase bramborova instant",
            "instant mash",
            "potatoes, mashed, dehydrated"
        ]
    ),
    c!("potato", "brambory vařené", 78.0, ["brambor", "potato"]),
    c!(
        "rice-cake",
        "rýžové chlebíčky",
        87.0,
        ["ryzove chlebic", "ryzove oplat", "rice cake"]
    ),
    c!(
        "rice-milk",
        "rýžové mléko",
        86.0,
        ["ryzove mlek", "rice milk", "rice drink"]
    ),
    c!(
        "rice-noodles",
        "rýžové nudle",
        53.0,
        ["ryzove nudl", "rice noodle"]
    ),
    c!(
        "brown-rice",
        "rýže natural (hnědá)",
        68.0,
        [
            "ryze natural",
            "ryze neloupan",
            "ryze hneda",
            "hneda ryze",
            "rice, brown",
            "brown rice"
        ]
    ),
    c!("rice", "rýže bílá vařená", 73.0, ["ryze", "rizot", "rice"]),
    c!(
        "instant-oats",
        "instantní ovesná kaše",
        79.0,
        [
            "instantni ovesn",
            "ovesna kase instant",
            "oatmeal, instant",
            "instant oat"
        ]
    ),
    c!(
        "cornflakes",
        "kukuřičné lupínky",
        81.0,
        ["cornflakes", "corn flakes", "kukuricne lupin"]
    ),
    c!("muesli", "müsli", 57.0, ["musli", "muesli", "granola"]),
    c!(
        "oats",
        "ovesná kaše z vloček",
        55.0,
        [
            "vlocky oves",
            "ovesne vlocky",
            "ovesn",
            "oats",
            "oatmeal",
            "porridge"
        ]
    ),
    c!("couscous", "kuskus", 65.0, ["kuskus", "couscous"]),
    c!(
        "barley",
        "kroupy (ječmen)",
        28.0,
        ["kroup", "jecmen", "barley"]
    ),
    c!(
        "sweet-corn",
        "kukuřice cukrová",
        52.0,
        ["kukurice cukrov", "kukurice", "corn, sweet", "sweet corn"]
    ),
    c!(
        "wholegrain-pasta",
        "celozrnné těstoviny",
        48.0,
        [
            "testoviny celozrn",
            "celozrnne testov",
            "whole-wheat pasta",
            "whole wheat pasta",
            "whole-wheat spaghetti"
        ]
    ),
    c!(
        "pasta",
        "těstoviny (špagety)",
        49.0,
        [
            "testovin",
            "spaget",
            "makaron",
            "nudle",
            "penne",
            "lasagn",
            "pasta",
            "spaghetti",
            "macaroni",
            "noodle"
        ]
    ),
    c!(
        "wholegrain-bread",
        "celozrnný a žitno-pšeničný chléb",
        74.0,
        [
            "chleb psenicny celozrn",
            "chleb celozrn",
            "celozrnny chleb",
            "chleb psenicno",
            "chleb zitn",
            "graham",
            "whole-wheat bread",
            "whole wheat bread",
            "bread, whole"
        ]
    ),
    c!("flatbread", "chapati", 52.0, ["chapati", "tortill"]),
    c!(
        "dumpling",
        "houskový knedlík (jako bílý chléb)",
        75.0,
        ["knedlik"],
        proxy
    ),
    c!(
        "flour",
        "pšeničná mouka a strouhanka (jako bílý chléb)",
        75.0,
        [
            "mouka psenic",
            "mouka hladk",
            "mouka polohrub",
            "mouka hrub",
            "strouhank",
            "wheat flour",
            "flour, wheat",
            "breadcrumb",
            "bread crumb"
        ],
        proxy
    ),
    c!(
        "white-bread",
        "bílé pečivo a chléb",
        75.0,
        [
            "chleb", "rohlik", "houska", "bulka", "bageta", "toust", "vanock", "pecivo", "bread",
            "bun ", "buns", "roll ", "rolls", "bagel", "baguette"
        ]
    ),
    c!("pumpkin", "dýně", 64.0, ["dyne", "pumpkin"]),
    c!("carrot", "mrkev vařená", 39.0, ["mrkev", "carrot"]),
    c!("lentils", "čočka", 32.0, ["cocka", "lentil"]),
    c!(
        "chickpeas",
        "cizrna",
        28.0,
        ["cizrn", "chickpea", "garbanzo"]
    ),
    c!(
        "soy",
        "sójové boby",
        16.0,
        ["soja ", "sojove boby", "soybean"]
    ),
    c!(
        "beans",
        "fazole",
        24.0,
        [
            "fazol",
            "kidney bean",
            "beans, kidney",
            "beans, black",
            "beans, pinto"
        ]
    ),
    c!(
        "watermelon",
        "meloun vodní",
        76.0,
        ["meloun vodni", "vodni meloun", "watermelon"]
    ),
    c!("pineapple", "ananas", 59.0, ["ananas", "pineapple"]),
    c!("banana", "banán", 51.0, ["banan", "banana"]),
    c!("mango", "mango", 51.0, ["mango"]),
    c!("orange", "pomeranč", 43.0, ["pomeranc", "orange"]),
    c!("dates", "datle", 42.0, ["datle", "dates"]),
    c!("apple", "jablko", 36.0, ["jablk", "apple"]),
    c!(
        "jam",
        "džem a marmeláda",
        49.0,
        ["dzem", "marmelad", "povidl", "jam ", "jams", "marmalade"]
    ),
    c!(
        "soy-milk",
        "sójové mléko",
        34.0,
        ["sojove mlek", "sojovy napoj", "soy milk", "soymilk"]
    ),
    c!("chocolate", "čokoláda", 40.0, ["cokolad", "chocolate"]),
    c!("ice-cream", "zmrzlina", 51.0, ["zmrzlin", "ice cream"]),
    c!(
        "yogurt",
        "ovocný jogurt",
        41.0,
        ["jogurt", "yogurt", "yoghurt"]
    ),
    c!(
        "milk",
        "mléko",
        39.0,
        ["mleko", "mlecn", "smetan", "milk", "cream"]
    ),
    c!("honey", "med", 61.0, ["med ", "honey"]),
    c!("sugar", "cukr", 65.0, ["cukr", "sugar", "sucrose"]),
    c!(
        "soft-drink",
        "slazená limonáda",
        59.0,
        ["limonad", "kola ", "cola", "soft drink", "soda,"]
    ),
    c!("popcorn", "popcorn", 65.0, ["popcorn"]),
];

/// Kategorie GI podle názvu potraviny.
pub fn lookup(name: &str) -> Option<&'static Category> {
    let hay: String = fold(name)
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    let hay = format!(" {} ", hay.split_whitespace().collect::<Vec<_>>().join(" "));
    TABLE
        .iter()
        .find(|c| c.keys.iter().any(|k| hay.contains(&format!(" {k}"))))
}

pub fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

/// GL na 100 g potraviny z využitelných sacharidů a GI. Bez GI se GL zná, jen když sacharidy skoro nejsou.
pub fn gl_food(carbs: Option<f64>, gi: Option<f64>) -> Option<f64> {
    match (carbs, gi) {
        (Some(c), Some(g)) => Some(round1(c * g / 100.0)),
        (Some(c), None) if c <= 1.0 => Some(0.0),
        _ => None,
    }
}

/// Podíl sacharidů jídla, který musí mít známý GI, aby odhad GL dával smysl.
pub const MIN_COVER: f64 = 0.7;

/// Odhad GL jídla ze surovin: `(gramy, sacharidy na 100 g, GL na 100 g)`. Vrací GL celé dávky a vážený GI.
/// Suroviny s neznámým GI se dopočtou průměrným GI ostatních, pokud pokrývají aspoň `MIN_COVER` sacharidů.
pub fn gl_mix(parts: &[(f64, Option<f64>, Option<f64>)]) -> (Option<f64>, Option<f64>) {
    let (mut total, mut covered, mut gl) = (0.0, 0.0, 0.0);
    for (g, carbs, gl100) in parts {
        let c = carbs.unwrap_or(0.0) * g / 100.0;
        total += c;
        if let Some(x) = gl100 {
            covered += c;
            gl += x * g / 100.0;
        }
    }
    let weight: f64 = parts.iter().map(|p| p.0).sum();
    if weight <= 0.0 {
        return (None, None);
    }
    if total <= weight / 100.0 {
        // sacharidy pod 1 g na 100 g
        return (Some(round1(gl)), None);
    }
    if covered <= 0.0 || covered / total < MIN_COVER {
        return (None, None);
    }
    let gi = gl / covered * 100.0;
    (Some(round1(gl * total / covered)), Some(gi.round()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prirazeni_podle_nazvu() {
        let id = |n: &str| lookup(n).map(|c| c.id);
        assert_eq!(id("Knedlík houskový, modelová receptura"), Some("dumpling"));
        assert_eq!(id("Knedlík bramborový, trh"), Some("potato-dumpling"));
        assert_eq!(
            id("Brambory zimní, loupané, vařené v nesolené vodě"),
            Some("potato")
        );
        assert_eq!(id("Brambory sladké (batáty, jamy)"), Some("sweet-potato"));
        assert_eq!(id("Hranolky bramborové, smažené, trh"), Some("fries"));
        assert_eq!(id("Rýže loupaná"), Some("rice"));
        assert_eq!(id("Rýže neloupaná (natural)"), Some("brown-rice"));
        assert_eq!(id("Těstoviny (špagety), nevaječné"), Some("pasta"));
        assert_eq!(id("Chléb pšeničný celozrnný"), Some("wholegrain-bread"));
        assert_eq!(id("Rohlík bílý"), Some("white-bread"));
        assert_eq!(id("Mouka pšeničná hladká"), Some("flour"));
        assert_eq!(id("Vločky ovesné"), Some("oats"));
        assert_eq!(id("Rice, white, long-grain, cooked"), Some("rice"));
        assert_eq!(id("Potatoes, boiled, cooked in skin"), Some("potato"));
        assert_eq!(id("Smetana ke šlehání, 30 % tuku"), Some("milk"));
        // celé slovo: med ano, medovník ne; maso nic
        assert_eq!(id("Med květový"), Some("honey"));
        assert_eq!(id("Medovník"), None);
        assert_eq!(id("Maso hovězí, svíčková"), None);
    }

    #[test]
    fn glykemicka_naloz() {
        assert_eq!(gl_food(Some(50.0), Some(75.0)), Some(37.5));
        assert_eq!(gl_food(Some(0.5), None), Some(0.0), "bez sacharidů");
        assert_eq!(gl_food(Some(20.0), None), None);
        // knedlík 160 g (45 g sach./100 g, GI 75) + maso 120 g bez sacharidů + omáčka 100 g s 8 g sach. bez GI
        let (gl, gi) = gl_mix(&[
            (160.0, Some(45.0), Some(33.75)),
            (120.0, Some(0.0), Some(0.0)),
            (100.0, Some(8.0), None),
        ]);
        // pokryto 72 g z 80 g → dopočet na 80 g při GI 75
        assert_eq!((gl, gi), (Some(60.0), Some(75.0)));
        // málo pokryté sacharidy = neznámé
        assert_eq!(
            gl_mix(&[(100.0, Some(10.0), Some(7.5)), (100.0, Some(40.0), None)]),
            (None, None)
        );
        // bez sacharidů
        assert_eq!(gl_mix(&[(150.0, Some(0.0), None)]).0, Some(0.0));
    }
}
