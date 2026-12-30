//! Spolupráce trenéra a sportovce se vzájemným schválením (#189).
//!
//! Žádost pošle trenér sportovci, nebo sportovec trenérovi; přijmout ji smí jen druhá strana.
//! Ukončit (nebo zrušit čekající žádost) smí kterákoli strana. Trenér pak přepíná mezi
//! sportovci, ke kterým má aktivní spolupráci; vidí jen to, co dovoluje jeho role.
use super::{now, random_hex, Auth, Role, User};
use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};

/// Vazba trenér (účet) ↔ sportovec (data).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Link {
    pub id: String,
    pub coach: String,
    pub athlete: i64,
    /// `false` = čekající žádost
    pub active: bool,
    /// žádost poslal trenér (jinak sportovec)
    pub by_coach: bool,
    /// kdo žádost poslal (jméno účtu)
    pub requested_by: String,
    pub created: i64,
}

/// Vazba z pohledu přihlášeného uživatele.
#[derive(Clone, Debug, Serialize)]
pub struct LinkView {
    pub id: String,
    /// jméno trenéra (z pohledu sportovce) nebo sportovce (z pohledu trenéra)
    pub other: String,
    pub athlete: i64,
    pub active: bool,
    /// čeká na moje schválení
    pub incoming: bool,
    pub requested_by: String,
    pub created: i64,
    /// Fotka druhé strany (#246): u sportovce s jedním účtem jeho, u trenéra trenérova.
    pub avatar: Option<String>,
}

const MAX_RESULTS: usize = 10;

/// Strana sportovce: kdo není trenér ani jen čtení (sportovec, správce).
fn athlete_side(r: Role) -> bool {
    matches!(r, Role::Athlete | Role::Admin)
}

impl Auth {
    /// Popis sportovce: jména účtů, které jsou jeho stranou (bez trenérů a diváků).
    pub fn athlete_label(&self, athlete: i64) -> String {
        let users = self.users.load().unwrap_or_default();
        let names: Vec<String> = users.iter().filter(|u| u.athlete == athlete && athlete_side(u.role)).map(|u| u.name.clone()).collect();
        if names.is_empty() {
            format!("sportovec {athlete}")
        } else {
            names.join(", ")
        }
    }

    /// Sportovci, jejichž data trenér smí vidět: vlastní přiřazený a aktivní spolupráce. Seřazení.
    pub fn coach_athletes(&self, coach: &str) -> Vec<i64> {
        let Some(u) = self.users.load().ok().and_then(|v| v.into_iter().find(|u| u.name == coach)) else { return vec![] };
        let mut v = vec![u.athlete];
        if u.role == Role::Coach {
            v.extend(self.links.load().unwrap_or_default().iter().filter(|l| l.active && l.coach == coach).map(|l| l.athlete));
        }
        v.sort_unstable();
        v.dedup();
        v
    }

    /// Sportovec, na jehož data jdou požadavky uživatele: u trenéra zvolený (dokud spolupráce trvá).
    pub(super) fn effective_athlete(&self, u: &User) -> i64 {
        match u.selected {
            Some(a) if u.role == Role::Coach && a != u.athlete => {
                let ok = self.links.load().unwrap_or_default().iter().any(|l| l.active && l.coach == u.name && l.athlete == a);
                if ok {
                    a
                } else {
                    u.athlete
                }
            }
            _ => u.athlete,
        }
    }

    /// Trenér si zvolí sportovce v přepínači.
    pub fn select_athlete(&self, coach: &str, athlete: i64) -> Result<()> {
        if !self.coach_athletes(coach).contains(&athlete) {
            bail!(crate::tr!("k tomuto sportovci nemáš přístup"));
        }
        self.users.update(|users| {
            let u = users.iter_mut().find(|u| u.name == coach).ok_or_else(|| anyhow!(crate::tr!("neznámý uživatel")))?;
            u.selected = Some(athlete);
            Ok(())
        })
    }

    /// Vyhledání protistrany pro žádost: trenér hledá sportovce, sportovec trenéra.
    /// Jen aktivní účty s odpovídající rolí, aspoň 2 znaky, max. 10 jmen.
    pub fn link_search(&self, from: &str, q: &str) -> Result<Vec<String>> {
        let q = q.trim().to_lowercase();
        if q.chars().count() < 2 {
            return Ok(vec![]);
        }
        let users = self.users.load()?;
        let me = users.iter().find(|u| u.name == from).ok_or_else(|| anyhow!(crate::tr!("neznámý uživatel")))?;
        let want = |r: Role| if me.role == Role::Coach { athlete_side(r) } else if athlete_side(me.role) { r == Role::Coach } else { false };
        Ok(users
            .iter()
            .filter(|u| u.active && u.name != from && want(u.role) && u.name.to_lowercase().contains(&q))
            .map(|u| u.name.clone())
            .take(MAX_RESULTS)
            .collect())
    }

    /// Žádost o spolupráci od `from` pro účet `target`.
    pub fn link_request(&self, from: &str, target: &str) -> Result<Link> {
        let users = self.users.load()?;
        let me = users.iter().find(|u| u.name == from && u.active).ok_or_else(|| anyhow!(crate::tr!("neznámý uživatel")))?;
        let other = users.iter().find(|u| u.name == target.trim() && u.active && u.name != from);
        let (coach, athlete, by_coach) = match (me.role, other) {
            (Role::Coach, Some(o)) if athlete_side(o.role) => (me.name.clone(), o.athlete, true),
            (r, Some(o)) if athlete_side(r) && o.role == Role::Coach => (o.name.clone(), me.athlete, false),
            (Role::Viewer, _) => bail!(crate::tr!("role jen čtení nemůže žádat o spolupráci")),
            _ => bail!(if me.role == Role::Coach { crate::tr!("takový sportovec neexistuje") } else { crate::tr!("takový trenér neexistuje") }),
        };
        let coach_own = users.iter().find(|u| u.name == coach).map(|u| u.athlete);
        if coach_own == Some(athlete) {
            bail!(crate::tr!("trenér už data tohoto sportovce vidí (má ho přiřazeného správcem)"));
        }
        let link = Link { id: random_hex(6), coach, athlete, active: false, by_coach, requested_by: from.to_string(), created: now() };
        self.links.update(|v| {
            if let Some(l) = v.iter().find(|l| l.coach == link.coach && l.athlete == link.athlete) {
                bail!(if l.active { crate::tr!("spolupráce už trvá") } else { crate::tr!("žádost už čeká na schválení") });
            }
            v.push(link.clone());
            Ok(())
        })?;
        Ok(link)
    }

    /// Je `name` stranou vazby? Vrací (strana trenéra, strana sportovce).
    fn link_sides(&self, name: &str, l: &Link) -> (bool, bool) {
        let u = self.users.load().ok().and_then(|v| v.into_iter().find(|u| u.name == name && u.active));
        let Some(u) = u else { return (false, false) };
        (l.coach == name && u.role == Role::Coach, athlete_side(u.role) && u.athlete == l.athlete)
    }

    /// Přijetí žádosti; smí jen strana, která ji neposlala.
    pub fn link_accept(&self, name: &str, id: &str) -> Result<Link> {
        let l = self.links.load()?.into_iter().find(|l| l.id == id).ok_or_else(|| anyhow!(crate::tr!("žádost neexistuje")))?;
        let (coach_side, athlete_side) = self.link_sides(name, &l);
        if l.active {
            bail!(crate::tr!("spolupráce už trvá"));
        }
        if !(if l.by_coach { athlete_side } else { coach_side }) {
            bail!(crate::tr!("tuto žádost přijímá druhá strana"));
        }
        self.links.update(|v| {
            let x = v.iter_mut().find(|x| x.id == id).ok_or_else(|| anyhow!(crate::tr!("žádost neexistuje")))?;
            x.active = true;
            Ok(x.clone())
        })
    }

    /// Ukončení spolupráce, odmítnutí nebo zrušení žádosti; smí kterákoli strana.
    pub fn link_remove(&self, name: &str, id: &str) -> Result<Link> {
        let l = self.links.load()?.into_iter().find(|l| l.id == id).ok_or_else(|| anyhow!(crate::tr!("spolupráce neexistuje")))?;
        let (c, a) = self.link_sides(name, &l);
        if !c && !a {
            bail!(crate::tr!("spolupráce neexistuje"));
        }
        self.links.update(|v| {
            v.retain(|x| x.id != id);
            Ok(())
        })?;
        Ok(l)
    }

    /// Vazby, kterých se uživatel týká.
    pub fn links_for(&self, name: &str) -> Vec<LinkView> {
        let mut out = vec![];
        for l in self.links.load().unwrap_or_default() {
            let (c, a) = self.link_sides(name, &l);
            if !c && !a {
                continue;
            }
            let incoming = !l.active && if l.by_coach { a } else { c };
            let other = if c { self.athlete_label(l.athlete) } else { l.coach.clone() };
            // popis sportovce může být víc jmen; fotka jen u jednoho skutečného účtu
            let avatar = self.users.load().unwrap_or_default().iter().any(|u| u.name == other).then(|| self.avatar_url(&other)).flatten();
            out.push(LinkView {
                avatar,
                other,
                id: l.id,
                athlete: l.athlete,
                active: l.active,
                incoming,
                requested_by: l.requested_by,
                created: l.created,
            });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn auth(name: &str) -> (std::sync::Arc<Auth>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("peaka-links-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let a = Auth::open(&dir).unwrap();
        a.create_user("admin", "dlouhe-heslo-1", Role::Admin).unwrap();
        a.create_user_for("petr", "dlouhe-heslo-2", Role::Athlete, 2).unwrap();
        a.create_user_for("jana", "dlouhe-heslo-3", Role::Athlete, 3).unwrap();
        a.create_user("trener", "dlouhe-heslo-4", Role::Coach).unwrap();
        a.create_user("divak", "dlouhe-heslo-5", Role::Viewer).unwrap();
        (a, dir)
    }

    #[test]
    fn zadost_trenera_schvaluje_sportovec() {
        let (a, dir) = auth("coach");
        assert_eq!(a.link_search("trener", "pe").unwrap(), vec!["petr"]);
        assert!(a.link_search("trener", "t").unwrap().is_empty(), "aspoň 2 znaky");
        assert!(a.link_search("trener", "div").unwrap().is_empty(), "jen sportovci");
        let l = a.link_request("trener", "petr").unwrap();
        assert!(a.link_request("trener", "petr").is_err(), "duplicitní žádost");
        assert!(a.link_accept("trener", &l.id).is_err(), "vlastní žádost nepřijme");
        assert!(a.link_accept("jana", &l.id).is_err(), "cizí sportovec nepřijme");
        assert_eq!(a.coach_athletes("trener"), vec![1]);
        assert!(a.links_for("petr")[0].incoming);
        a.link_accept("petr", &l.id).unwrap();
        assert_eq!(a.coach_athletes("trener"), vec![1, 2]);

        // přepnutí na sportovce 2 platí v relaci, po ukončení spolupráce zpět na vlastního
        let t = a.login("trener", "dlouhe-heslo-4", "1.1.1.1").unwrap();
        assert_eq!(a.session(&t).unwrap().athlete, 1);
        a.select_athlete("trener", 2).unwrap();
        assert_eq!(a.session(&t).unwrap().athlete, 2);
        assert!(a.select_athlete("trener", 3).is_err());
        a.link_remove("petr", &l.id).unwrap();
        assert_eq!(a.session(&t).unwrap().athlete, 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn zadost_sportovce_schvaluje_trener() {
        let (a, dir) = auth("athlete");
        assert_eq!(a.link_search("jana", "tren").unwrap(), vec!["trener"]);
        assert!(a.link_request("jana", "petr").is_err(), "sportovec žádá jen trenéra");
        assert!(a.link_request("divak", "trener").is_err(), "divák nežádá");
        assert!(a.link_request("admin", "trener").is_err(), "trenér už sportovce 1 vidí");
        let l = a.link_request("jana", "trener").unwrap();
        assert!(!l.by_coach);
        assert!(a.link_accept("jana", &l.id).is_err());
        assert!(a.links_for("trener")[0].incoming);
        assert_eq!(a.links_for("trener")[0].other, "jana");
        a.link_accept("trener", &l.id).unwrap();
        assert_eq!(a.coach_athletes("trener"), vec![1, 3]);
        assert!(a.link_remove("petr", &l.id).is_err(), "cizí nesmí ukončit");
        a.link_remove("trener", &l.id).unwrap();
        assert!(a.links_for("jana").is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }
}
