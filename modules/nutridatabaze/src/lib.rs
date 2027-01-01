//! Modul `nutridatabaze`: ruční import databáze základních potravin z NutriDatabáze (#369).
//!
//! NutriDatabáze (Databáze složení potravin ČR, ÚZEI) dává export CSV jen registrovaným uživatelům, proto ji
//! Peaka nestahuje ani nepřibaluje: uživatel soubor nahraje ve webu (`POST /m/nutridatabaze/import`) a může
//! to kdykoli zopakovat s novější verzí. Potraviny se uloží do vlastní databáze (#344) se zdrojem
//! `nutridatabaze` a kódem potraviny; opakovaný import je aktualizuje, nic se nezdvojí a zápisy v deníku si
//! drží své hodnoty. Hodnoty jsou na 100 g jedlého podílu; sacharidy = využitelné (`CHO`) jako na štítku.
use anyhow::{bail, Result};
use axum::{
    body::Bytes,
    extract::{DefaultBodyLimit, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use peaka_core::{
    auth::may,
    food::{self, Food, Nutrients},
    module::{Capability, Manifest, Module, NavEntry, NavPlace},
    runtime::Runtime,
};
use serde::Serialize;
use std::{collections::HashMap, sync::Arc};

pub const ID: &str = "nutridatabaze";
const MAX_BYTES: usize = 10 * 1024 * 1024;
/// Kolik přeskočených řádků se vypíše.
const SKIPPED_MAX: usize = 50;

static MANIFEST: Manifest = Manifest {
    id: ID,
    name: peaka_core::tr!("NutriDatabáze"),
    description: peaka_core::tr!("Ruční import databáze základních potravin z NutriDatabáze (Databáze složení potravin ČR) do Jídelníčku ze souboru CSV."),
    version: 1,
    capabilities: &[Capability::View],
    config: &[],
    permissions: &["nutridatabaze:read", "nutridatabaze:write"],
    nav: &[NavEntry { label: peaka_core::tr!("Import NutriDatabáze"), path: "", place: NavPlace::Page("/jidlo"), icon: "upload" }],
    default_enabled: true,
};

pub struct NutriDatabaze;

// ---------- čtení exportu ----------

/// Text souboru: UTF-8 (i s BOM), jinak Windows-1250 (export NutriDatabáze).
pub fn decode(bytes: &[u8]) -> String {
    let b = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        Err(_) => encoding_rs::WINDOWS_1250.decode(b).0.into_owned(),
    }
}

/// Řádek rozdělený středníkem (uvozovky obalují pole se středníkem, `""` = uvozovka).
fn split(line: &str) -> Vec<String> {
    let (mut out, mut cur, mut quoted) = (vec![], String::new(), false);
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cur.push('"');
                chars.next();
            }
            // uvozovky obalují jen celé pole; uvnitř textu jsou obyčejný znak
            '"' if !quoted && cur.trim().is_empty() => {
                cur.clear();
                quoted = true;
            }
            '"' if quoted && chars.peek().is_none_or(|n| *n == ';') => quoted = false,
            ';' if !quoted => out.push(std::mem::take(&mut cur).trim().to_string()),
            _ => cur.push(c),
        }
    }
    out.push(cur.trim().to_string());
    out
}

/// Číslo s čárkou i tečkou; `-`, prázdné nebo nesmysl = neznámé.
fn number(s: &str) -> Option<f64> {
    let t = s.trim().replace(',', ".");
    if t.is_empty() || t == "-" {
        return None;
    }
    t.parse::<f64>().ok().filter(|x| x.is_finite() && *x >= 0.0)
}

/// Kód sloupce bez jednotky: „ENERC [kJ]“ → („ENERC“, „kJ“).
fn column(h: &str) -> (String, String) {
    let h = h.trim();
    match h.split_once('[') {
        Some((code, unit)) => (code.trim().to_uppercase(), unit.trim_end_matches(']').trim().to_string()),
        None => (h.to_uppercase(), String::new()),
    }
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Skipped {
    pub line: usize,
    pub name: String,
    pub reason: String,
}

#[derive(Debug)]
pub struct Parsed {
    pub foods: Vec<Food>,
    pub skipped: Vec<Skipped>,
    pub rows: usize,
}

/// Export NutriDatabáze → potraviny. Chybějící povinné sloupce = chyba celého souboru, chybný řádek se přeskočí.
pub fn parse(bytes: &[u8]) -> Result<Parsed> {
    let text = decode(bytes);
    let mut lines = text.lines().enumerate().filter(|(_, l)| !l.trim().is_empty());
    let Some((_, head)) = lines.next() else { bail!(peaka_core::tr!("soubor je prázdný")) };
    let cols: HashMap<String, (usize, String)> = split(head).iter().enumerate().map(|(i, h)| {
        let (code, unit) = column(h);
        (code, (i, unit))
    }).collect();
    let idx = |code: &str| cols.get(code).map(|(i, _)| *i);
    let (Some(code_i), Some(name_i)) = (idx("ORIGFDCD"), idx("ORIGFDNM")) else {
        bail!(peaka_core::tr!("tohle není export NutriDatabáze: chybí sloupce OrigFdCd a OrigFdNm"));
    };
    // energie může být ve dvou sloupcích stejného kódu (kJ a kcal)
    let energy: Vec<(usize, String)> = split(head).iter().enumerate().filter_map(|(i, h)| {
        let (c, u) = column(h);
        (c == "ENERC").then(|| (i, u.to_lowercase()))
    }).collect();
    if energy.is_empty() {
        bail!(peaka_core::tr!("tohle není export NutriDatabáze: chybí sloupec ENERC (energie)"));
    }
    let (mut foods, mut skipped, mut rows) = (vec![], vec![], 0);
    for (n, line) in lines {
        rows += 1;
        let f = split(line);
        let get = |i: Option<usize>| i.and_then(|i| f.get(i)).map(String::as_str).unwrap_or("");
        let val = |code: &str| number(get(idx(code)));
        let name: String = get(Some(name_i)).split_whitespace().collect::<Vec<_>>().join(" ");
        let code = get(Some(code_i)).trim().to_string();
        let skip = |reason: String| Skipped { line: n + 1, name: name.clone(), reason };
        if code.is_empty() || name.is_empty() {
            skipped.push(skip(peaka_core::tr!("chybí kód nebo název").to_string()));
            continue;
        }
        let kcal = energy.iter().find(|(_, u)| u == "kcal").and_then(|(i, _)| number(get(Some(*i))))
            .or_else(|| energy.iter().find(|(_, u)| u == "kj").and_then(|(i, _)| number(get(Some(*i)))).map(|kj| (kj / 4.184 * 10.0).round() / 10.0));
        if kcal.is_none() {
            skipped.push(skip(peaka_core::tr!("chybí energie").to_string()));
            continue;
        }
        // sůl: NACL [g], jinak ze sodíku (NA v mg)
        let salt = val("NACL").or_else(|| {
            let (i, unit) = cols.get("NA")?;
            let na = number(get(Some(*i)))?;
            let g = if unit.eq_ignore_ascii_case("g") { na } else { na / 1000.0 };
            Some((g * 2.5 * 100.0).round() / 100.0)
        });
        let per100 = Nutrients { kcal, protein: val("PROT"), carbs: val("CHO"), sugar: val("SUGAR"), fat: val("FAT"), sat_fat: val("FASAT"), fiber: val("FIBT"), salt };
        let food = Food { source: ID.into(), external_id: code, kind: "food".into(), name: name.chars().take(200).collect(), per100, ..Default::default() };
        match food::validate(food) {
            Ok(f) => foods.push(f),
            Err(e) => skipped.push(skip(format!("{e:#}"))),
        }
    }
    Ok(Parsed { foods, skipped, rows })
}

// ---------- API ----------

#[derive(Serialize)]
struct Imported {
    rows: usize,
    added: usize,
    updated: usize,
    skipped_count: usize,
    skipped: Vec<Skipped>,
}

#[derive(Serialize)]
struct Data {
    count: usize,
    last_import: Option<String>,
    can_write: bool,
}

fn json_err(code: StatusCode, msg: String) -> Response {
    (code, Json(serde_json::json!({ "error": msg }))).into_response()
}

/// Import souboru: přečíst, uložit jedním zápisem.
pub fn import_bytes(rt: &Runtime, bytes: &[u8]) -> Result<(Parsed, food::Bulk)> {
    let mut p = parse(bytes)?;
    if p.foods.is_empty() {
        bail!(peaka_core::tr!("v souboru není žádná potravina s energií"));
    }
    let bulk = food::save_many(rt, std::mem::take(&mut p.foods))?;
    Ok((p, bulk))
}

async fn import(State(rt): State<Arc<Runtime>>, body: Bytes) -> Response {
    match tokio::task::spawn_blocking(move || import_bytes(&rt, &body)).await {
        Ok(Ok((p, b))) => Json(Imported { rows: p.rows, added: b.added, updated: b.updated, skipped_count: p.skipped.len(), skipped: p.skipped.into_iter().take(SKIPPED_MAX).collect() }).into_response(),
        Ok(Err(e)) => json_err(StatusCode::BAD_REQUEST, format!("{e:#}")),
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn data(State(rt): State<Arc<Runtime>>) -> Response {
    match food::load(&rt) {
        Ok(all) => {
            let mine: Vec<&Food> = all.iter().filter(|f| f.source == ID).collect();
            let last_import = mine.iter().map(|f| f.updated.clone()).max();
            Json(Data { count: mine.len(), last_import, can_write: may("nutridatabaze:write") }).into_response()
        }
        Err(e) => json_err(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")),
    }
}

impl Module for NutriDatabaze {
    fn manifest(&self) -> &'static Manifest {
        &MANIFEST
    }

    fn router(&self, rt: Arc<Runtime>) -> Option<Router> {
        Some(Router::new().route("/data", get(data)).route("/import", post(import).layer(DefaultBodyLimit::max(MAX_BYTES))).with_state(rt))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use peaka_core::store::Store;

    // syntetický export ve tvaru NutriDatabáze (vymyšlené kódy a hodnoty), v kódování Windows-1250
    const SAMPLE: &str = "OrigFdCd; OrigFdNm; EngFdNam; SciNam; EDIBLE; ENERC [kJ]; ENERC [kcal]; FAT [g]; FASAT [g]; CHOT [g]; CHO [g]; SUGAR [g]; FIBT [g]; PROT [g]; NA [mg]; NACL [g]; WATER [g]\r\n\
9001; Vločky ovesné, ukázka; Oat flakes; ; 1.00; 1550; 370; 7.0; 1.2; 68.0; 58,5; 1.1; 9.5; 13.0; 5; 0.01; 9.0\r\n\
9002; Sýr \"ukázkový\"; Cheese; ; 1.00; 1400; -; 25; 16; 0; 0; 0; 0; 26; 600; -; 40\r\n\
9003; Bez energie; No energy; ; 1.00; -; -; 1; 0; 1; 1; 0; 0; 1; 0; 0; 98\r\n\
; Bez kódu; ; ; 1.00; 100; 24; 0; 0; 5; 5; 1; 0; 1; 0; 0; 90\r\n\
9004; Chyba, cukry nad sacharidy; Err; ; 1.00; 400; 95; 0; 0; 10; 10; 40; 0; 1; 0; 0; 80\r\n\r\n";

    fn cp1250(s: &str) -> Vec<u8> {
        encoding_rs::WINDOWS_1250.encode(s).0.into_owned()
    }

    #[test]
    fn cteni_exportu() {
        let p = parse(&cp1250(SAMPLE)).unwrap();
        assert_eq!(p.rows, 5);
        let oat = &p.foods[0];
        assert_eq!((oat.name.as_str(), oat.external_id.as_str(), oat.source.as_str()), ("Vločky ovesné, ukázka", "9001", ID));
        // sacharidy = využitelné (CHO), ne celkové; desetinná čárka
        assert_eq!((oat.per100.kcal, oat.per100.carbs, oat.per100.fiber, oat.per100.salt), (Some(370.0), Some(58.5), Some(9.5), Some(0.01)));
        // kcal z kJ, sůl ze sodíku (600 mg → 1,5 g)
        let cheese = &p.foods[1];
        assert_eq!((cheese.name.as_str(), cheese.per100.kcal, cheese.per100.salt), ("Sýr \"ukázkový\"", Some(334.6), Some(1.5)));
        assert_eq!(p.foods.len(), 3, "{:?}", p.skipped);
        assert_eq!(p.skipped.iter().map(|s| s.line).collect::<Vec<_>>(), [4, 5]);
        // stejný soubor v UTF-8 s BOM
        let utf = [b"\xEF\xBB\xBF".as_slice(), SAMPLE.as_bytes()].concat();
        assert_eq!(parse(&utf).unwrap().foods[0].name, "Vločky ovesné, ukázka");
        // cizí soubor
        assert!(parse(b"a;b;c\n1;2;3").unwrap_err().to_string().contains("OrigFdCd"));
        assert!(parse(b"").is_err());
        assert_eq!(split("1; \"a; b\"; c \"d\"; \"e \"\"f\"\"\""), ["1", "a; b", "c \"d\"", "e \"f\""]);
    }

    #[test]
    fn import_a_opakovani() {
        let dir = std::env::temp_dir().join(format!("peaka-nutridatabaze-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let rt = Runtime::with_env(Store::open(&dir).unwrap(), vec![Arc::new(NutriDatabaze)], Box::new(|_| None)).unwrap();
        let (p, b) = import_bytes(&rt, &cp1250(SAMPLE)).unwrap();
        assert_eq!((b.added, b.updated, p.skipped.len()), (3, 0, 2));
        let (_, b) = import_bytes(&rt, &cp1250(SAMPLE)).unwrap();
        assert_eq!((b.added, b.updated), (0, 3), "opakovaný import nic nezdvojí");
        assert_eq!(food::search(&food::load(&rt).unwrap(), "vlocky", 10).len(), 1, "najde se i bez diakritiky");
        assert!(import_bytes(&rt, b"OrigFdCd;OrigFdNm;ENERC [kcal]\n1;Voda;-\n").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
