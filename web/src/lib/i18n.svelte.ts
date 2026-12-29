// Překlady rozhraní (#216). Texty jsou v locale/<jazyk>.po (gettext), při sestavení se převedou
// na JSON (plugin ve vite.config.ts) a načte se jen zvolený jazyk.
//
//   t('Synchronizovat')                         text
//   t('Ahoj {jmeno}', { jmeno })                 s hodnotou
//   tn('{n} trénink', '{n} tréninky', n)         množné číslo (čeština má tři tvary, třetí je v cs.po)
//   tc('sloveso', 'Uložit')                       stejný text v jiném významu (msgctxt)
//
// Text musí být pevný řetězec v uvozovkách, ať ho najde `npm run i18n` (scripts/i18n.mjs).

/** Jazyky rozhraní. `complete` = přeložené celé; jen ty se volí automaticky podle prohlížeče. */
export const LANGS = [
  { code: 'cs', name: 'Čeština', locale: 'cs-CZ', complete: true },
  { code: 'en', name: 'English', locale: 'en-GB', complete: false },
] as const;
export type Lang = (typeof LANGS)[number]['code'];

/** Pořadí tvarů množného čísla v .po podle kategorií Intl.PluralRules. */
const PLURAL_ORDER: Record<Lang, Intl.LDMLPluralRule[][]> = {
  cs: [['one'], ['few'], ['many', 'other']],
  en: [['one'], ['other', 'zero', 'two', 'few', 'many']],
};

type Catalog = Record<string, string | string[]>;
const loaders = import.meta.glob<{ default: Catalog }>('../../locale/*.po');
const KEY = 'peaka-lang';

const state = $state({ lang: 'cs' as Lang, catalog: {} as Catalog });

const known = (l: string | null | undefined): l is Lang => LANGS.some((x) => x.code === l);

/** Jazyk podle prohlížeče, jen z úplně přeložených. */
function browserLang(): Lang {
  for (const l of navigator.languages ?? [navigator.language]) {
    const code = l.slice(0, 2).toLowerCase();
    if (LANGS.some((x) => x.code === code && x.complete)) return code as Lang;
  }
  return 'cs';
}

/** Aktuální jazyk. */
export const lang = () => state.lang;

/** Locale pro Intl (data, čísla) podle jazyka. */
export const locale = () => LANGS.find((x) => x.code === state.lang)!.locale;

/** Načte a přepne jazyk. `persist` = zapamatovat v prohlížeči (volba uživatele je hlavně na serveru). */
export async function setLang(l: Lang, persist = true) {
  const load = loaders[`../../locale/${l}.po`];
  const catalog = load ? (await load()).default : {};
  state.catalog = catalog;
  state.lang = l;
  document.documentElement.lang = l;
  if (persist) localStorage.setItem(KEY, l);
}

/** Start aplikace: jazyk z minula (z prohlížeče), jinak podle nastavení prohlížeče. */
export async function initI18n() {
  const saved = localStorage.getItem(KEY);
  await setLang(known(saved) ? saved : browserLang(), false);
}

/** Jazyk uložený u uživatele na serveru (`null` = podle prohlížeče). */
export async function applyUserLang(l: string | null | undefined) {
  if (known(l)) {
    if (l !== state.lang) await setLang(l);
    else localStorage.setItem(KEY, l);
  } else {
    localStorage.removeItem(KEY);
    const b = browserLang();
    if (b !== state.lang) await setLang(b, false);
  }
}

function fill(s: string, params?: Record<string, unknown>): string {
  return params ? s.replace(/\{(\w+)\}/g, (m, k: string) => (k in params ? String(params[k]) : m)) : s;
}

function pluralIndex(n: number): number {
  const cat = new Intl.PluralRules(locale()).select(n);
  const i = PLURAL_ORDER[state.lang].findIndex((cats) => cats.includes(cat));
  return i < 0 ? PLURAL_ORDER[state.lang].length - 1 : i;
}

function lookup(ctx: string, id: string): string | string[] | undefined {
  return state.catalog[ctx ? `${ctx}\u0004${id}` : id];
}

/** Přeložený text. */
export function t(id: string, params?: Record<string, unknown>): string {
  return tc('', id, params);
}

/**
 * Text ze serveru (název modulu, položka menu, role…), označený v Rustu `tr!("…")` (#220).
 * Neznámý text (data, starší server) se vrátí beze změny.
 */
export function ts(id: string | null | undefined, params?: Record<string, unknown>): string {
  return id ? tc('', id, params) : '';
}

/** Přeložený text v kontextu (stejný český text s jiným významem). */
export function tc(ctx: string, id: string, params?: Record<string, unknown>): string {
  const s = lookup(ctx, id);
  return fill(typeof s === 'string' && s ? s : id, params);
}

/** Množné číslo: `{n}` se nahradí číslem. */
export function tn(one: string, many: string, n: number, params?: Record<string, unknown>): string {
  return tcn('', one, many, n, params);
}

export function tcn(ctx: string, one: string, many: string, n: number, params?: Record<string, unknown>): string {
  const s = lookup(ctx, one);
  const forms = Array.isArray(s) ? s : [];
  const str = forms[pluralIndex(n)] || (n === 1 ? one : many);
  return fill(str, { n: new Intl.NumberFormat(locale()).format(n), ...params });
}
