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

pub mod activities;
pub mod activity_api;
pub mod api;
pub mod audit;
pub mod calendar;
pub mod admin_api;
pub mod calendar_api;
pub mod detail;
pub mod easy_pace;
pub mod auth;
pub mod health;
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
pub mod workout;
pub mod zones;
