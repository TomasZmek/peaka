//! Data pro widget na ploše telefonu (#257): `GET /api/v1/widget`.
//!
//! Jeden malý JSON pro jeden pohled, aby widget udělal jediný požadavek: dnešní a zítřejší trénink, týden,
//! regenerace, nejbližší závod a poslední aktivita. Texty jsou přeložené podle jazyka účtu a čísla
//! naformátovaná, widget nic nepočítá. Přístup: relace, nebo API token s oprávněním `widget:read`
//! (hlavička `Authorization: Bearer …`, pro klienty bez hlaviček i parametr `?token=`). CORS jen pro původy
//! z `PEAKA_WIDGET_ORIGINS`, odpověď s `ETag` a `Cache-Control: private, max-age=600`.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use anyhow::Result;
use axum::extract::State;
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use chrono::{Duration, Local, NaiveDate};
use serde::Serialize;

use crate::calendar;
use crate::calendar_api::WorkoutPreview;
use crate::i18n;
use crate::overview::{self, Overview};
use crate::runtime::Runtime;
use crate::auth;

pub const PATH: &str = "/api/v1/widget";
/// Jak dlouho smí widget (a mezipaměť cestou) odpověď držet; víc ho iOS stejně neobnovuje.
const MAX_AGE: u32 = 600;

#[derive(Serialize, Debug, PartialEq)]
pub struct Widget {
    pub locale: String,
    pub date: String,
    pub today: Day,
    pub tomorrow: Day,
    pub week: Week,
    pub readiness: Readiness,
    /// Karty zapnutých modulů (zátěž, VO2max, váha…) už jako text, jako na Přehledu.
    pub cards: Vec<Card>,
    pub next_race: Option<Race>,
    pub last_activity: Option<LastActivity>,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Day {
    pub date: String,
    /// „Dnes“, „Zítra“ v jazyce účtu.
    pub label: String,
    pub items: Vec<Item>,
    /// Nic v plánu, nebo jen volno.
    pub rest: bool,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Item {
    pub text: String,
    /// `running` | `strength` | `cycling` | `swimming` | `rest` | …
    pub kind: &'static str,
    pub done: bool,
    /// `planned` | `done` | `missed` | `skipped`
    pub state: &'static str,
    /// Kroky tréninku ve zkratce (`2 km volně · 6× 1 km @5:30 · …`).
    pub steps: Option<String>,
    /// Stav v hodinkách přeložený (`v hodinkách`, `nepovedlo se odeslat`…).
    pub watch: Option<String>,
    /// Napárovaná aktivita (`Intervaly · 11,9 km`).
    pub activity: Option<String>,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Week {
    pub km: f64,
    pub km_text: String,
    pub done: usize,
    pub planned: usize,
    pub text: String,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Readiness {
    /// Nejhorší tón z karet modulů: `ok` | `warn` | `bad` | prázdný (nic nevíme).
    pub tone: &'static str,
    pub hrv: Option<Metric>,
    pub rhr: Option<Metric>,
    pub sleep: Option<Metric>,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Metric {
    pub label: String,
    pub value: f64,
    pub text: String,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Card {
    pub module: &'static str,
    pub title: String,
    pub value: String,
    pub note: String,
    pub tone: &'static str,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Race {
    pub name: String,
    pub date: String,
    pub days: i64,
    pub days_text: String,
    pub distance_text: Option<String>,
    pub goal_text: Option<String>,
    pub pace_text: Option<String>,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct LastActivity {
    pub name: String,
    pub date: String,
    pub km_text: Option<String>,
    pub pace_text: Option<String>,
    pub duration_text: Option<String>,
}

pub fn router(rt: Arc<Runtime>) -> Router {
    Router::new().route(PATH, get(handler)).with_state(rt)
}

async fn handler(State(rt): State<Arc<Runtime>>, headers: HeaderMap) -> Response {
    let lang = auth::current().and_then(|u| u.lang.clone()).unwrap_or_else(|| i18n::lang(&headers).to_string());
    let today = Local::now().date_naive();
    let w = match build(&rt, today, &lang) {
        Ok(w) => w,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")).into_response(),
    };
    let body = serde_json::to_vec(&w).unwrap_or_default();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    body.hash(&mut h);
    let etag = format!("\"w{:x}\"", h.finish());
    let mut r = if headers.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()).is_some_and(|v| v.split(',').any(|t| t.trim() == etag)) {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        ([(header::CONTENT_TYPE, "application/json")], body).into_response()
    };
    let rh = r.headers_mut();
    rh.insert(header::CACHE_CONTROL, HeaderValue::from_str(&format!("private, max-age={MAX_AGE}")).expect("hlavička"));
    if let Ok(v) = HeaderValue::from_str(&etag) {
        rh.insert(header::ETAG, v);
    }
    cors(&headers, rh);
    r
}

/// Povolené původy pro CORS z `PEAKA_WIDGET_ORIGINS` (čárkami); výchozí žádný.
fn allowed_origins() -> Vec<String> {
    std::env::var("PEAKA_WIDGET_ORIGINS").unwrap_or_default().split(',').map(|s| s.trim().trim_end_matches('/').to_string()).filter(|s| !s.is_empty()).collect()
}

fn cors(req: &HeaderMap, out: &mut HeaderMap) {
    let Some(origin) = req.get(header::ORIGIN).and_then(|v| v.to_str().ok()) else { return };
    if !allowed_origins().iter().any(|o| o == origin) {
        return;
    }
    if let Ok(v) = HeaderValue::from_str(origin) {
        out.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, v);
        out.insert(header::VARY, HeaderValue::from_static("Origin"));
        out.insert(header::ACCESS_CONTROL_ALLOW_HEADERS, HeaderValue::from_static("authorization, if-none-match"));
        out.insert(header::ACCESS_CONTROL_ALLOW_METHODS, HeaderValue::from_static("GET, OPTIONS"));
        out.insert(header::ACCESS_CONTROL_EXPOSE_HEADERS, HeaderValue::from_static("etag"));
        out.insert(header::ACCESS_CONTROL_MAX_AGE, HeaderValue::from_static("86400"));
    }
}

/// Odpověď na předběžný dotaz CORS (`OPTIONS`) ještě před přihlášením; nic z dat neobsahuje.
pub fn preflight(method: &Method, path: &str, headers: &HeaderMap) -> Option<Response> {
    if method != Method::OPTIONS || path != PATH {
        return None;
    }
    let mut r = StatusCode::NO_CONTENT.into_response();
    cors(headers, r.headers_mut());
    Some(r)
}

/// Token z parametru `?token=` (jen pro tento endpoint): pro widgety, které neumí poslat hlavičku.
pub fn query_token(path: &str, query: Option<&str>) -> Option<String> {
    if path != PATH {
        return None;
    }
    form_urlencoded::parse(query?.as_bytes()).find(|(k, _)| k == "token").map(|(_, v)| v.into_owned()).filter(|v| !v.is_empty())
}

pub fn build(rt: &Runtime, today: NaiveDate, lang: &str) -> Result<Widget> {
    let ov = overview::build(rt, today)?;
    let workouts = crate::calendar_api::load_workouts(rt, crate::easy_pace::estimate(rt, today).sec_per_km)?;
    let tomorrow = today + Duration::days(1);
    let t = tomorrow.to_string();
    let plans_tomorrow = calendar::load_plans(rt, &t, &t)?;
    let acts_tomorrow = calendar::load_acts(rt, &t, &t)?;
    let day_tomorrow = overview::build_week(&plans_tomorrow, &acts_tomorrow, tomorrow).into_iter().next();
    let cards = rt
        .enabled()
        .iter()
        .flat_map(|m| {
            let id = m.manifest().id;
            m.cards(rt).into_iter().map(move |c| crate::module::Card { module: id, ..c })
        })
        // widget vidí souhrn karet podle role; token widget:read jiná oprávnění nemá
        .filter(|c| c.permission.is_none_or(|p| auth::current().is_none_or(|u| u.role.allows(p))))
        .collect();
    Ok(assemble(&ov, day_tomorrow, &workouts, cards, today, lang))
}

/// Složení odpovědi z hotových dat (čisté, kvůli testům).
fn assemble(
    ov: &Overview,
    tomorrow: Option<overview::Day>,
    workouts: &HashMap<String, WorkoutPreview>,
    cards: Vec<crate::module::Card>,
    today: NaiveDate,
    lang: &str,
) -> Widget {
    let f = Fmt { lang };
    let tx = |s: &str| i18n::t(lang, s);
    let today_s = today.to_string();
    let day = |d: Option<&overview::Day>, date: &str, label: &str| -> Day {
        let items: Vec<Item> = d
            .map(|d| {
                d.plans
                    .iter()
                    .map(|p| {
                        let done = p.activity.is_some() || p.status == "done";
                        let state = if done {
                            "done"
                        } else if p.status == "skipped" {
                            "skipped"
                        } else if date < today_s.as_str() {
                            "missed"
                        } else {
                            "planned"
                        };
                        let wo = workouts.get(&p.id);
                        Item {
                            text: p.text.clone(),
                            kind: p.kind,
                            done,
                            state,
                            steps: wo.filter(|w| w.status == "ok" && !w.lines.is_empty()).map(|w| steps(&w.lines)),
                            watch: wo.and_then(|w| w.push.as_ref()).map(|ps| {
                                tx(match ps.state.as_str() {
                                    "sent" => tr!("v hodinkách"),
                                    "failed" => tr!("nepovedlo se odeslat"),
                                    "queued" => tr!("odesílá se"),
                                    _ => tr!("připraveno nasucho"),
                                })
                            }),
                            activity: p.activity.as_ref().map(|a| match a.km {
                                Some(k) => format!("{} · {}", a.name, f.km(k)),
                                None => a.name.clone(),
                            }),
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        let rest = items.iter().all(|i| crate::calendar::no_training(i.kind));
        Day { date: date.to_string(), label: label.to_string(), items, rest }
    };
    let today_day = ov.week.days.iter().find(|d| d.date == today_s);
    let tomorrow_s = (today + Duration::days(1)).to_string();

    let h = &ov.health;
    let metric = |label: &str, m: &overview::Metric, text: &dyn Fn(f64) -> String| {
        m.last.map(|v| Metric { label: tx(label), value: v, text: text(v) })
    };
    let cards: Vec<Card> = cards
        .into_iter()
        .map(|c| Card {
            module: c.module,
            title: tx(&c.title),
            value: [f.value(&c.value), tx(&c.unit)].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" "),
            note: tx(&c.note),
            tone: c.tone,
        })
        .collect();
    let rank = |t: &str| match t {
        "bad" => 3,
        "warn" => 2,
        "ok" => 1,
        _ => 0,
    };
    let tone = cards.iter().map(|c| c.tone).max_by_key(|t| rank(t)).unwrap_or("");

    Widget {
        locale: lang.to_string(),
        date: today_s.clone(),
        today: day(today_day, &today_s, &tx(tr!("Dnes"))),
        tomorrow: day(tomorrow.as_ref(), &tomorrow_s, &tx(tr!("Zítra"))),
        week: Week {
            km: ov.week.km,
            km_text: f.km(ov.week.km),
            done: ov.week.done,
            planned: ov.week.planned,
            text: tx(&trf!("splněno {done} z {planned}", done = ov.week.done, planned = ov.week.planned)),
        },
        readiness: Readiness {
            tone,
            hrv: metric(tr!("HRV (7 dní)"), &h.hrv, &|v| format!("{} ms", f.num(v, 0))),
            rhr: metric(tr!("Klidový tep"), &h.rhr, &|v| format!("{} bpm", f.num(v, 0))),
            sleep: metric(tr!("Spánek"), &h.sleep_s, &|v| clock_hm(v)),
        },
        cards,
        next_race: ov.next_race.as_ref().map(|r| Race {
            name: r.name.clone(),
            date: r.date.clone(),
            days: r.days,
            days_text: tx(&trf!("dní do závodu: {n}", n = r.days)),
            distance_text: r.distance_m.map(|m| f.km(m / 1000.0)),
            goal_text: r.goal_time_s.map(clock),
            pace_text: r.distance_m.zip(r.goal_time_s).filter(|(m, _)| *m > 0.0).map(|(m, s)| pace(s / (m / 1000.0))),
        }),
        last_activity: ov.recent.first().map(|a| LastActivity {
            name: a.name.clone(),
            date: a.date.clone(),
            km_text: a.distance_m.filter(|m| *m > 0.0).map(|m| f.km(m / 1000.0)),
            pace_text: a.avg_speed.filter(|s| *s > 0.0 && a.typ.contains("running")).map(|s| pace(1000.0 / s)),
            duration_text: a.duration_s.map(clock),
        }),
    }
}

/// Čísla podle jazyka: čeština desetinná čárka, angličtina tečka.
struct Fmt<'a> {
    lang: &'a str,
}

impl Fmt<'_> {
    fn num(&self, v: f64, digits: usize) -> String {
        let s = format!("{v:.digits$}");
        if self.lang == "cs" {
            s.replace('.', ",")
        } else {
            s
        }
    }
    fn km(&self, v: f64) -> String {
        format!("{} km", self.num(v, 1))
    }
    /// Hodnota karty modulu je desetinné číslo s tečkou, nebo text (`1:50:52`).
    fn value(&self, v: &str) -> String {
        match v.parse::<f64>() {
            Ok(n) if v.contains('.') => self.num(n, v.split('.').nth(1).map_or(0, str::len)),
            _ => v.to_string(),
        }
    }
}

/// Kroky tréninku na jeden řádek: odsazené řádky pod `6×` patří do opakování,
/// `rozklus 2 km · 6× (úsek 1 km @5:30, pauza 2 min) · výklus 2 km`.
fn steps(lines: &[String]) -> String {
    let mut out: Vec<String> = vec![];
    let mut group: Option<(String, Vec<String>)> = None;
    let flush = |g: &mut Option<(String, Vec<String>)>, out: &mut Vec<String>| {
        if let Some((head, inner)) = g.take() {
            out.push(if inner.is_empty() { head } else { format!("{head} ({})", inner.join(", ")) });
        }
    };
    for l in lines {
        let t = l.trim();
        if t.is_empty() {
            continue;
        }
        if let (true, Some((_, inner))) = (l.starts_with(' '), group.as_mut()) {
            inner.push(t.to_string());
            continue;
        }
        flush(&mut group, &mut out);
        if t.ends_with('×') {
            group = Some((t.to_string(), vec![]));
        } else {
            out.push(t.to_string());
        }
    }
    flush(&mut group, &mut out);
    out.join(" · ")
}

/// `1:45:00`, `52:10`.
fn clock(s: f64) -> String {
    let s = s.round() as i64;
    let (h, m, sec) = (s / 3600, s % 3600 / 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{sec:02}")
    } else {
        format!("{m}:{sec:02}")
    }
}

/// Spánek `7 h 12 min`.
fn clock_hm(s: f64) -> String {
    let m = (s / 60.0).round() as i64;
    format!("{} h {} min", m / 60, m % 60)
}

/// Tempo `4:59 /km` ze sekund na kilometr.
fn pace(sec_per_km: f64) -> String {
    let s = sec_per_km.round() as i64;
    format!("{}:{:02} /km", s / 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overview::{ActRef, Health, PlanItem};

    fn ov(today: &str) -> Overview {
        let day = |date: &str, plans: Vec<PlanItem>| overview::Day { date: date.into(), plans, extra: vec![] };
        Overview {
            today: today.into(),
            week: overview::Week {
                from: "2030-01-07".into(),
                to: "2030-01-13".into(),
                days: vec![day(
                    today,
                    vec![PlanItem {
                        id: "p1".into(),
                        text: "Intervaly 6×1 km".into(),
                        status: "planned".into(),
                        kind: "running",
                        activity: Some(ActRef { id: "a1".into(), name: "Ranní běh".into(), km: Some(11.94) }),
                    }],
                )],
                km: 20.44,
                moving_s: 0.0,
                prev_moving_s: 0.0,
                planned: 5,
                done: 2,
            },
            volume: vec![],
            health: Health {
                hrv: overview::Metric { last: Some(62.0), ..Default::default() },
                sleep_s: overview::Metric { last: Some(7.0 * 3600.0 + 12.0 * 60.0), ..Default::default() },
                ..Default::default()
            },
            next_race: Some(overview::Race { name: "Syntetický půlmaraton".into(), date: "2030-03-10".into(), days: 60, distance_m: Some(21097.5), goal_time_s: Some(6300.0) }),
            recent: vec![],
            cards: vec![],
            watch: Default::default(),
        }
    }

    #[test]
    fn tvar_a_formaty() {
        let today: NaiveDate = "2030-01-09".parse().unwrap();
        let mut wo = HashMap::new();
        wo.insert(
            "p2".to_string(),
            WorkoutPreview {
                name: "x".into(),
                status: "ok".into(),
                reason: None,
                lines: vec!["2 km volně".into(), "6× 1 km @5:30".into()],
                km: None,
                min: None,
                push: Some(crate::calendar_api::PushState { state: "sent".into(), note: None, at: None, date: String::new() }),
            },
        );
        let tomorrow = overview::Day {
            date: "2030-01-10".into(),
            plans: vec![PlanItem { id: "p2".into(), text: "Intervaly".into(), status: "planned".into(), kind: "running", activity: None }],
            extra: vec![],
        };
        let card = crate::module::Card {
            module: "readiness",
            title: "Poměr zátěže".into(),
            value: "1.04".into(),
            unit: String::new(),
            note: "v pořádku".into(),
            tone: "ok",
            href: String::new(),
            permission: None,
        };
        let w = assemble(&ov("2030-01-09"), Some(tomorrow), &wo, vec![card], today, "cs");
        assert_eq!(w.today.label, "Dnes");
        assert!(w.today.items[0].done);
        assert_eq!(w.today.items[0].state, "done");
        assert_eq!(w.today.items[0].activity.as_deref(), Some("Ranní běh · 11,9 km"));
        assert_eq!(w.tomorrow.items[0].steps.as_deref(), Some("2 km volně · 6× 1 km @5:30"));
        assert_eq!(w.tomorrow.items[0].watch.as_deref(), Some("v hodinkách"));
        assert_eq!(w.week.km_text, "20,4 km");
        assert_eq!(w.week.text, "splněno 2 z 5");
        assert_eq!(w.readiness.hrv.as_ref().unwrap().text, "62 ms");
        assert_eq!(w.readiness.sleep.as_ref().unwrap().text, "7 h 12 min");
        assert!(w.readiness.rhr.is_none());
        assert_eq!(w.cards[0].value, "1,04");
        assert_eq!(w.readiness.tone, "ok");
        let r = w.next_race.unwrap();
        assert_eq!((r.goal_text.as_deref(), r.pace_text.as_deref(), r.distance_text.as_deref()), (Some("1:45:00"), Some("4:59 /km"), Some("21,1 km")));
        assert!(w.last_activity.is_none());
        let en = assemble(&ov("2030-01-09"), None, &HashMap::new(), vec![], today, "en");
        assert_eq!(en.week.km_text, "20.4 km");
        assert!(en.tomorrow.rest && en.tomorrow.items.is_empty());
    }

    #[test]
    fn kroky_na_radek() {
        let l = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(steps(&l(&["rozklus 2 km", "6×", "  úsek 1 km @5:30", "  pauza 2 min", "výklus 2 km"])), "rozklus 2 km · 6× (úsek 1 km @5:30, pauza 2 min) · výklus 2 km");
        assert_eq!(steps(&l(&["2×", "  úsek 100 m", "6×", "  úsek 1 km"])), "2× (úsek 100 m) · 6× (úsek 1 km)");
        assert_eq!(steps(&l(&["běh 10 km"])), "běh 10 km");
    }

    #[test]
    fn token_v_adrese_jen_pro_widget() {
        assert_eq!(query_token(PATH, Some("token=abc&x=1")).as_deref(), Some("abc"));
        assert_eq!(query_token(PATH, Some("x=1")), None);
        assert_eq!(query_token(PATH, Some("token=")), None);
        assert_eq!(query_token("/api/v1/prehled", Some("token=abc")), None);
    }

    #[test]
    fn cors_jen_povolene_puvody() {
        // proměnná prostředí je sdílená mezi testy: jediný test, který ji mění
        std::env::set_var("PEAKA_WIDGET_ORIGINS", "https://widget.example, https://b.example/");
        let mut req = HeaderMap::new();
        req.insert(header::ORIGIN, HeaderValue::from_static("https://b.example"));
        let r = preflight(&Method::OPTIONS, PATH, &req).unwrap();
        assert_eq!(r.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN], "https://b.example");
        req.insert(header::ORIGIN, HeaderValue::from_static("https://zly.example"));
        let r = preflight(&Method::OPTIONS, PATH, &req).unwrap();
        assert!(r.headers().get(header::ACCESS_CONTROL_ALLOW_ORIGIN).is_none());
        assert!(preflight(&Method::GET, PATH, &req).is_none());
        assert!(preflight(&Method::OPTIONS, "/api/v1/prehled", &req).is_none());
        std::env::remove_var("PEAKA_WIDGET_ORIGINS");
    }
}
