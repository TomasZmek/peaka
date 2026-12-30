//! Přímé čtení tabulky přes Google Sheets API (#250), bez n8n.
//!
//! Přihlášení servisním účtem Google: JSON klíč leží v souboru, jehož cestu dá env
//! `GOOGLE_SERVICE_ACCOUNT_FILE` (volume, nikdy v gitu ani v datech Peaky). Tabulku trenérka
//! (nebo sportovec) sdílí s e-mailem servisního účtu jen pro čtení. Peaka podepíše JWT (RS256),
//! vymění ho za přístupový token s rozsahem `spreadsheets.readonly` a načte jen listy, které
//! import zná (plán, dotazník, poznámky, platby); `Info`, `VÝŽIVA` a další listy se vůbec nestahují.
use anyhow::{anyhow, bail, Context, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::parse::{self, Grid};

pub const KEY_ENV: &str = "GOOGLE_SERVICE_ACCOUNT_FILE";
pub const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
pub const SHEETS_BASE: &str = "https://sheets.googleapis.com/v4/spreadsheets";
const SCOPE: &str = "https://www.googleapis.com/auth/spreadsheets.readonly";

/// Servisní účet z JSON klíče (jen potřebné položky).
#[derive(Deserialize)]
pub struct ServiceAccount {
    pub client_email: String,
    private_key: String,
}

impl std::fmt::Debug for ServiceAccount {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // soukromý klíč se nikdy nevypíše
        f.debug_struct("ServiceAccount").field("client_email", &self.client_email).finish_non_exhaustive()
    }
}

impl ServiceAccount {
    /// Načte klíč ze souboru. Chyba nikdy neobsahuje obsah souboru.
    pub fn load(path: &str) -> Result<Self> {
        let raw = std::fs::read(path).map_err(|_| anyhow!(peaka_core::trf!("soubor s klíčem servisního účtu nejde přečíst ({path})")))?;
        let sa: ServiceAccount = serde_json::from_slice(&raw).map_err(|_| anyhow!(peaka_core::tr!("soubor s klíčem není JSON klíč servisního účtu Google")))?;
        if !sa.client_email.contains('@') || !sa.private_key.contains("PRIVATE KEY") {
            bail!(peaka_core::tr!("soubor s klíčem není JSON klíč servisního účtu Google"));
        }
        Ok(sa)
    }

    /// Klíč z proměnné prostředí `GOOGLE_SERVICE_ACCOUNT_FILE`; `None` = přímé čtení není nastavené.
    pub fn from_env() -> Option<Result<Self>> {
        let path = std::env::var(KEY_ENV).ok().filter(|p| !p.trim().is_empty())?;
        Some(Self::load(path.trim()))
    }

    pub(crate) fn key_pair(&self) -> Result<ring::rsa::KeyPair> {
        let body: String = self.private_key.lines().filter(|l| !l.starts_with("-----")).map(str::trim).collect();
        let der = base64::engine::general_purpose::STANDARD.decode(body).map_err(|_| anyhow!(peaka_core::tr!("soukromý klíč servisního účtu je poškozený")))?;
        ring::rsa::KeyPair::from_pkcs8(&der).map_err(|_| anyhow!(peaka_core::tr!("soukromý klíč servisního účtu je poškozený")))
    }

    /// Podepsaný JWT pro výměnu za token (RFC 7523).
    pub fn assertion(&self, token_url: &str, now: u64) -> Result<String> {
        let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"RS256","typ":"JWT"}"#);
        let claims = json!({"iss": self.client_email, "scope": SCOPE, "aud": token_url, "iat": now, "exp": now + 3600});
        let input = format!("{header}.{}", URL_SAFE_NO_PAD.encode(claims.to_string()));
        let kp = self.key_pair()?;
        let mut sig = vec![0; kp.public().modulus_len()];
        kp.sign(&ring::signature::RSA_PKCS1_SHA256, &ring::rand::SystemRandom::new(), input.as_bytes(), &mut sig).map_err(|_| anyhow!("RS256"))?;
        Ok(format!("{input}.{}", URL_SAFE_NO_PAD.encode(sig)))
    }
}

/// ID tabulky z ID nebo celé adresy `https://docs.google.com/spreadsheets/d/<id>/edit…`.
pub fn spreadsheet_id(s: &str) -> Option<String> {
    let s = s.trim();
    let id = s.split("/d/").nth(1).map_or(s, |rest| rest.split(['/', '?', '#']).next().unwrap_or(""));
    (id.len() >= 20 && id.len() <= 100 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')).then(|| id.to_string())
}

/// Listy, které import zná; ostatní se nestahují.
pub fn wanted(title: &str) -> bool {
    let n = parse::norm(title);
    n.starts_with("treninkovy plan") || n.starts_with("dotaznik") || n.starts_with("poznamky") || n == "platby"
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn client() -> reqwest::Client {
    reqwest::Client::builder().timeout(Duration::from_secs(60)).build().unwrap_or_default()
}

/// Chyba Googlu česky; tělo odpovědi se nevypisuje celé (může obsahovat data).
fn google_error(code: u16, what: &str) -> anyhow::Error {
    match code {
        400 | 401 if what == "token" => anyhow!(peaka_core::tr!("Google odmítl servisní účet (zrušený klíč nebo špatné hodiny serveru)")),
        403 => anyhow!(peaka_core::tr!("servisní účet nemá k tabulce přístup: sdílej ji s jeho e-mailem (stačí čtení) a zapni Google Sheets API v projektu")),
        404 => anyhow!(peaka_core::tr!("tabulka s tímto ID neexistuje")),
        429 => anyhow!(peaka_core::tr!("Google hlásí limit požadavků, zkusí se to příště")),
        c => anyhow!(peaka_core::trf!("Google vrátil HTTP {c}")),
    }
}

/// Přístupový token pro servisní účet.
pub async fn token(http: &reqwest::Client, sa: &ServiceAccount, token_url: &str) -> Result<String> {
    let jwt = sa.assertion(token_url, now())?;
    let r = http
        .post(token_url)
        .form(&[("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"), ("assertion", jwt.as_str())])
        .send()
        .await
        .map_err(|_| anyhow!(peaka_core::tr!("Google není dostupný (síť)")))?;
    if !r.status().is_success() {
        return Err(google_error(r.status().as_u16(), "token"));
    }
    let v: Value = r.json().await.context("token")?;
    v.get("access_token").and_then(|t| t.as_str()).map(str::to_string).context(peaka_core::tr!("Google nevrátil přístupový token"))
}

/// Listy tabulky, které import zná, jako `(název, mřížka)`; plus názvy přeskočených listů.
pub async fn fetch(http: &reqwest::Client, base: &str, token: &str, id: &str) -> Result<(Vec<(String, Grid)>, Vec<String>)> {
    let net = |_| anyhow!(peaka_core::tr!("Google není dostupný (síť)"));
    let r = http.get(format!("{base}/{id}")).query(&[("fields", "sheets.properties.title")]).bearer_auth(token).send().await.map_err(net)?;
    if !r.status().is_success() {
        return Err(google_error(r.status().as_u16(), "meta"));
    }
    let meta: Value = r.json().await.context("meta")?;
    let titles: Vec<String> = meta
        .pointer("/sheets")
        .and_then(|s| s.as_array())
        .map(|a| a.iter().filter_map(|s| s.pointer("/properties/title").and_then(|t| t.as_str()).map(str::to_string)).collect())
        .unwrap_or_default();
    let (want, skipped): (Vec<String>, Vec<String>) = titles.into_iter().partition(|t| wanted(t));
    if want.is_empty() {
        bail!(peaka_core::tr!("v tabulce není žádný list, který Peaka zná (Tréninkový plán RRRR, Dotazník, Poznámky, Platby)"));
    }
    let mut q: Vec<(&str, String)> = want.iter().map(|t| ("ranges", format!("'{}'", t.replace('\'', "''")))).collect();
    q.push(("valueRenderOption", "FORMATTED_VALUE".into()));
    q.push(("majorDimension", "ROWS".into()));
    let r = http.get(format!("{base}/{id}/values:batchGet")).query(&q).bearer_auth(token).send().await.map_err(net)?;
    if !r.status().is_success() {
        return Err(google_error(r.status().as_u16(), "values"));
    }
    let body: crate::Body = r.json().await.context(peaka_core::tr!("Google vrátil neplatnou odpověď"))?;
    Ok((body.into_sheets(), skipped))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn id_z_adresy() {
        let id = "1AbCdEfGhIjKlMnOpQrStUvWxYz0123456789_-xy";
        assert_eq!(spreadsheet_id(id).as_deref(), Some(id));
        assert_eq!(spreadsheet_id(&format!("https://docs.google.com/spreadsheets/d/{id}/edit#gid=0")).as_deref(), Some(id));
        assert!(spreadsheet_id("krátké").is_none());
        assert!(spreadsheet_id("../../etc/passwd/aaaaaaaaaaaaaaaaaaaaa").is_none());
    }

    #[test]
    fn jen_zname_listy() {
        assert!(wanted("Tréninkový plán 2026") && wanted("Dotazník klienta") && wanted("Poznámky") && wanted("Platby"));
        assert!(!wanted("Info") && !wanted("VÝŽIVA"));
    }

    #[test]
    fn spatny_klic() {
        let dir = std::env::temp_dir().join(format!("peaka-sa-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("k.json");
        std::fs::write(&p, "tajné heslo 123").unwrap();
        let e = ServiceAccount::load(p.to_str().unwrap()).unwrap_err().to_string();
        assert!(!e.contains("heslo"), "chyba nesmí vypsat obsah souboru");
        assert!(ServiceAccount::load("/neexistuje.json").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
