//! Překlad stránek, které skládá server (přihlášení, první spuštění, odepřený přístup), #220.
//!
//! Ostatní texty překládá webová aplikace; tyhle stránky se zobrazí dřív, než se web načte. Překlady jsou
//! ze stejných `web/locale/*.po` (vložené při sestavení), texty se v kódu značí `tr!` / `trf!` jako jinde.
//! Jazyk: cookie `peaka-lang` (nastavuje ji web podle volby uživatele), jinak hlavička `Accept-Language`.
use axum::http::{header, HeaderMap};
use regex::Regex;
use std::{collections::HashMap, sync::OnceLock};

/// Jazyky s překladem na serveru (čeština je zdrojový jazyk, nepotřebuje katalog).
const CATALOGS: &[(&str, &str)] = &[("en", include_str!("../../../web/locale/en.po"))];

/// Cookie s jazykem rozhraní (`web/src/lib/i18n.svelte.ts`).
pub const LANG_COOKIE: &str = "peaka-lang";

struct Catalog {
    msgs: HashMap<String, String>,
    /// šablony s parametry `{jméno}`: regulární výraz, jména parametrů, msgid
    templates: Vec<(Regex, Vec<String>, String)>,
}

/// Jazyk stránky z cookie nebo `Accept-Language`; neznámý = čeština.
pub fn lang(headers: &HeaderMap) -> &'static str {
    let known = |code: &str| -> Option<&'static str> {
        let code = code.trim().get(..2)?.to_ascii_lowercase();
        if code == "cs" {
            return Some("cs");
        }
        CATALOGS.iter().map(|(l, _)| *l).find(|l| *l == code)
    };
    let cookie = headers.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(';')).find_map(|c| {
        let (k, v) = c.trim().split_once('=')?;
        (k == LANG_COOKIE).then(|| known(v)).flatten()
    });
    if let Some(l) = cookie {
        return l;
    }
    let accept = headers.get(header::ACCEPT_LANGUAGE).and_then(|v| v.to_str().ok()).unwrap_or("");
    accept.split(',').find_map(|part| known(part.split(';').next().unwrap_or(""))).unwrap_or("cs")
}

/// Pevný text v jazyce `lang`; neznámý text (nebo čeština) zůstane, jak je.
pub fn t(lang: &str, text: &str) -> String {
    translate(lang, text).unwrap_or_else(|| text.to_string())
}

/// Hotová česká zpráva (i s hodnotami z `trf!`) v jazyce `lang`, stejně jako `ts()` ve webu.
fn translate(lang: &str, text: &str) -> Option<String> {
    let cat = catalog(lang)?;
    if let Some(s) = cat.msgs.get(text) {
        return Some(s.clone());
    }
    for (re, names, id) in &cat.templates {
        if let Some(c) = re.captures(text) {
            let mut out = cat.msgs[id].clone();
            for (i, n) in names.iter().enumerate() {
                let v = c.get(i + 1).map_or("", |m| m.as_str());
                out = out.replace(&format!("{{{n}}}"), &t(lang, v));
            }
            return Some(out);
        }
    }
    None
}

fn catalog(lang: &str) -> Option<&'static Catalog> {
    static CACHE: OnceLock<Vec<(&'static str, Catalog)>> = OnceLock::new();
    let all = CACHE.get_or_init(|| CATALOGS.iter().map(|(l, src)| (*l, parse(src))).collect());
    all.iter().find(|(l, _)| *l == lang).map(|(_, c)| c)
}

/// Jednoduché čtení `.po`: jen položky bez kontextu a bez plurálu, s přeloženým `msgstr`.
fn parse(src: &str) -> Catalog {
    let mut msgs = HashMap::new();
    let (mut id, mut s, mut cur, mut skip) = (String::new(), String::new(), 0u8, false);
    let mut flush = |id: &mut String, s: &mut String, skip: &mut bool| {
        if !*skip && !id.is_empty() && !s.is_empty() {
            msgs.insert(std::mem::take(id), std::mem::take(s));
        }
        id.clear();
        s.clear();
        *skip = false;
    };
    for line in src.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with("msgctxt ") {
            flush(&mut id, &mut s, &mut skip);
            skip = true;
            cur = 3;
        } else if let Some(rest) = line.strip_prefix("msgid ") {
            // po msgctxt patří msgid ke stejné položce (s kontextem, vynechá se)
            if cur != 3 {
                flush(&mut id, &mut s, &mut skip);
            }
            id = unquote(rest);
            cur = 1;
        } else if line.starts_with("msgid_plural ") || line.starts_with("msgstr[") {
            skip = true;
            cur = 0;
        } else if let Some(rest) = line.strip_prefix("msgstr ") {
            s = unquote(rest);
            cur = 2;
        } else if line.starts_with('"') {
            match cur {
                1 => id.push_str(&unquote(line)),
                2 => s.push_str(&unquote(line)),
                _ => {}
            }
        }
    }
    flush(&mut id, &mut s, &mut skip);
    let mut templates: Vec<(Regex, Vec<String>, String, usize)> = msgs
        .keys()
        .filter(|k| k.contains('{'))
        .filter_map(|k| {
            let mut names = vec![];
            let mut re = String::from("^");
            let mut fixed = 0;
            let mut rest = k.as_str();
            while let Some(a) = rest.find('{') {
                let Some(b) = rest[a..].find('}') else { break };
                let name = &rest[a + 1..a + b];
                if !name.chars().all(|c| c.is_alphanumeric() || c == '_') || name.is_empty() {
                    return None;
                }
                re.push_str(&regex::escape(&rest[..a]));
                fixed += rest[..a].len();
                re.push_str("([\\s\\S]*?)");
                names.push(name.to_string());
                rest = &rest[a + b + 1..];
            }
            re.push_str(&regex::escape(rest));
            fixed += rest.len();
            re.push('$');
            (fixed > 0).then(|| Regex::new(&re).ok().map(|r| (r, names, k.clone(), fixed))).flatten()
        })
        .collect();
    templates.sort_by(|a, b| b.3.cmp(&a.3).then_with(|| a.2.cmp(&b.2)));
    Catalog { msgs, templates: templates.into_iter().map(|(r, n, k, _)| (r, n, k)).collect() }
}

/// Obsah řetězce v uvozovkách z `.po` (escape `\"`, `\\`, `\n`, `\t`).
fn unquote(s: &str) -> String {
    let s = s.trim();
    let s = s.strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or(s);
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(o) => out.push(o),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn h(pairs: &[(header::HeaderName, &str)]) -> HeaderMap {
        let mut m = HeaderMap::new();
        for (k, v) in pairs {
            m.insert(k, HeaderValue::from_str(v).unwrap());
        }
        m
    }

    #[test]
    fn jazyk_stranky() {
        assert_eq!(lang(&h(&[])), "cs");
        assert_eq!(lang(&h(&[(header::ACCEPT_LANGUAGE, "en-US,en;q=0.9,cs;q=0.8")])), "en");
        assert_eq!(lang(&h(&[(header::ACCEPT_LANGUAGE, "de-DE,cs;q=0.5")])), "cs");
        assert_eq!(lang(&h(&[(header::ACCEPT_LANGUAGE, "en"), (header::COOKIE, "a=b; peaka-lang=cs")])), "cs", "volba ve webu má přednost");
        assert_eq!(lang(&h(&[(header::COOKIE, "peaka-lang=xx")])), "cs");
    }

    #[test]
    fn preklad_z_po() {
        let c = parse("msgid \"\"\nmsgstr \"\"\n\"Language: en\\n\"\n\n#: x\nmsgid \"Ahoj\"\nmsgstr \"Hello\"\n\nmsgctxt \"k\"\nmsgid \"Cíl\"\nmsgstr \"Goal\"\n\nmsgid \"{n} běh\"\nmsgid_plural \"{n} běhy\"\nmsgstr[0] \"{n} run\"\nmsgstr[1] \"{n} runs\"\n\nmsgid \"\"\n\"Role {role} nemá \"\n\"oprávnění {p}.\"\nmsgstr \"Role {role} lacks permission {p}.\"\n");
        assert_eq!(c.msgs.get("Ahoj").map(String::as_str), Some("Hello"));
        assert!(!c.msgs.contains_key("Cíl"), "kontext se vynechá");
        assert!(!c.msgs.contains_key("{n} běh"), "plurál se vynechá");
        assert_eq!(c.templates.len(), 1);
        // skutečný katalog: šablona i vnořený text
        assert_eq!(t("en", "Přihlášení"), "Sign in");
        assert_eq!(t("cs", "Přihlášení"), "Přihlášení");
        assert_eq!(t("en", "Role trenér nemá oprávnění users:manage."), "Role coach lacks permission users:manage.");
        assert_eq!(t("en", "neznámý text"), "neznámý text");
    }
}
