//! Osobní tajné hodnoty uživatelů (např. klíč k AI pro převod plánu, #30).
//!
//! Uloží se do datového volume (`auth/secrets.json`, práva 0600), vedle účtů. V gitu, obrazu,
//! `settings.json` ani v env nejsou a do webu se nikdy nevracejí celé, jen jejich konec ([`tail`]).
//! Klíčem je jméno uživatele, takže každý uživatel má své hodnoty (příprava na více uživatelů, #178).
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Mutex,
};

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Secret {
    value: String,
    saved: i64,
}

type Map = BTreeMap<String, BTreeMap<String, Secret>>;

/// Osobní klíč k OpenAI: jeden na uživatele, sdílí ho všechny moduly, které OpenAI volají
/// (převod plánu, AI rozbor), aby se nezadával dvakrát (#307).
pub const OPENAI_KEY: &str = "openai_api_key";

/// Co o uložené hodnotě smí vidět web: konec a kdy byla uložena.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct SecretInfo {
    pub tail: String,
    pub saved: i64,
}

pub struct Secrets {
    path: PathBuf,
    lock: Mutex<()>,
}

/// Konec hodnoty pro zobrazení (`…a1B2`); krátká hodnota se neukáže vůbec.
pub fn tail(v: &str) -> String {
    let chars: Vec<char> = v.chars().collect();
    if chars.len() < 12 {
        return "…".into();
    }
    format!("…{}", chars[chars.len() - 4..].iter().collect::<String>())
}

impl Secrets {
    /// `dir` = adresář účtů (`data/auth`).
    pub fn new(dir: &Path) -> Self {
        Secrets { path: dir.join("secrets.json"), lock: Mutex::new(()) }
    }

    fn load(&self) -> Result<Map> {
        if !self.path.exists() {
            return Ok(Map::new());
        }
        let raw = std::fs::read(&self.path).with_context(|| format!("čtení {}", self.path.display()))?;
        serde_json::from_slice(&raw).with_context(|| format!("formát {}", self.path.display()))
    }

    fn save(&self, map: &Map) -> Result<()> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = self.path.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(map)?)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
        }
        std::fs::rename(&tmp, &self.path)?;
        Ok(())
    }

    pub fn get(&self, user: &str, key: &str) -> Result<Option<String>> {
        let _g = self.lock.lock().unwrap();
        Ok(self.load()?.get(user).and_then(|m| m.get(key)).map(|s| s.value.clone()))
    }

    pub fn info(&self, user: &str, key: &str) -> Result<Option<SecretInfo>> {
        let _g = self.lock.lock().unwrap();
        Ok(self.load()?.get(user).and_then(|m| m.get(key)).map(|s| SecretInfo { tail: tail(&s.value), saved: s.saved }))
    }

    pub fn set(&self, user: &str, key: &str, value: &str) -> Result<()> {
        let _g = self.lock.lock().unwrap();
        let mut map = self.load()?;
        let saved = chrono::Utc::now().timestamp();
        map.entry(user.to_string()).or_default().insert(key.to_string(), Secret { value: value.to_string(), saved });
        self.save(&map)
    }

    /// Smaže hodnotu; `false` = nebyla uložená.
    pub fn remove(&self, user: &str, key: &str) -> Result<bool> {
        let _g = self.lock.lock().unwrap();
        let mut map = self.load()?;
        let Some(m) = map.get_mut(user) else { return Ok(false) };
        let had = m.remove(key).is_some();
        if m.is_empty() {
            map.remove(user);
        }
        if had {
            self.save(&map)?;
        }
        Ok(had)
    }

    /// Uživatelé, kteří mají hodnotu `key` uloženou (seřazení podle jména).
    pub fn owners(&self, key: &str) -> Result<Vec<String>> {
        let _g = self.lock.lock().unwrap();
        Ok(self.load()?.into_iter().filter(|(_, m)| m.contains_key(key)).map(|(u, _)| u).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ulozeni_a_smazani() {
        let dir = std::env::temp_dir().join(format!("peaka-secrets-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let s = Secrets::new(&dir);
        assert_eq!(s.get("a", "k").unwrap(), None);
        s.set("a", "k", "sk-test-0123456789abcd").unwrap();
        s.set("b", "jiny", "x").unwrap();
        assert_eq!(s.get("a", "k").unwrap().as_deref(), Some("sk-test-0123456789abcd"));
        assert_eq!(s.info("a", "k").unwrap().unwrap().tail, "…abcd");
        assert_eq!(s.get("b", "k").unwrap(), None, "hodnoty jsou po uživatelích");
        assert_eq!(s.owners("k").unwrap(), ["a"]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join("secrets.json")).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        assert!(s.remove("a", "k").unwrap());
        assert!(!s.remove("a", "k").unwrap());
        assert!(s.owners("k").unwrap().is_empty());
        assert_eq!(tail("krátké"), "…");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
