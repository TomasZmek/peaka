//! Jádro Peaky. Nezná žádný modul; moduly závisí na něm (docs/BLUEPRINT.md).

/// Text rozhraní, který posílá server a překládá až webová aplikace (#220).
///
/// Vrací český text beze změny (jde použít i ve `static`); je to jen značka pro `web/scripts/i18n.mjs`,
/// který texty v `tr!("…")` vytáhne do `web/locale/*.po` stejně jako `t('…')` z webu. Web je zobrazí
/// přes `ts()`. Text musí být pevný literál; hodnoty patří do parametrů `{jméno}`.
/// `tr!("kontext", "text")` = text v kontextu (stejný český text s jiným významem).
#[macro_export]
macro_rules! tr {
    ($s:literal) => {
        $s
    };
    ($ctx:literal, $s:literal) => {
        $s
    };
}

/// Zpráva s hodnotami ze serveru, kterou přeloží až web (#220): `trf!("dny zdraví: {n}, chyb: {chyb}")`.
///
/// Je to `format!` s pevnou šablonou (parametry jen pojmenované, i zachycené proměnné, i s formátem `{v:.1}`).
/// Šablona jde do `web/locale/*.po` (formát se vynechá: `{v}`); web v hotové české zprávě pozná šablonu,
/// vytáhne z ní hodnoty a dosadí je do překladu. Funguje tak i pro zprávy uložené dřív (běhy jobů).
#[macro_export]
macro_rules! trf {
    ($s:literal $(, $($a:tt)*)?) => {
        format!($s $(, $($a)*)?)
    };
}

pub mod activities;
pub mod activity_api;
pub mod athlete;
pub mod api;
pub mod audit;
pub mod calendar;
pub mod admin_api;
pub mod calendar_api;
pub mod detail;
pub mod easy_pace;
pub mod dishes;
pub mod food;
pub mod gi;
pub mod auth;
pub mod health;
pub mod i18n;
pub mod ingest;
pub mod jobs;
pub mod lactate;
pub mod manual;
mod migrate;
pub mod module;
pub mod overview;
pub mod runtime;
pub mod schema;
pub mod secrets;
pub mod settings;
pub mod store;
pub mod totp;
pub mod watch_api;
pub mod web;
pub mod weight;
pub mod widget;
pub mod wellness;
pub mod workout;
pub mod zones;
