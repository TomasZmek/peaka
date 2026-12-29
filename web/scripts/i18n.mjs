// Překlady rozhraní v souborech gettext .po (#216).
//
//   node scripts/i18n.mjs extract   vytáhne texty z kódu do locale/messages.pot a doplní je do locale/*.po
//   node scripts/i18n.mjs check     ověří, že .po sedí s kódem a jsou přeložené (npm run check, CI)
//
// Texty v kódu: t('…'), tn('jeden', 'víc', n), tc('kontext', '…'), tcn('kontext', 'jeden', 'víc', n).
// Texty ze serveru (#220): tr!("…") a tr!("kontext", "…") v Rustu (crates/, modules/); web je zobrazí přes ts().
// Zdrojový jazyk je čeština: msgid je český text. cs.po proto potřebuje jen plurály (čeština má tři tvary),
// ostatní jazyky musí mít přeložené všechno.
import { readFileSync, writeFileSync, readdirSync, statSync, existsSync } from 'node:fs';
import { join, relative, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import gettext from 'gettext-parser';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const SRC = join(root, 'src');
/** Rust jádro a moduly (v Dockeru zkopírované vedle /web). */
const RUST = ['crates', 'modules'].map((d) => join(root, '..', d));
const LOCALE = join(root, 'locale');
/** Jazyky a jejich plurálová pravidla (stejná jako v src/lib/i18n.svelte.ts). */
export const LANGS = {
  cs: { name: 'Čeština', plural: 'nplurals=3; plural=(n==1) ? 0 : (n>=2 && n<=4) ? 1 : 2;' },
  en: { name: 'English', plural: 'nplurals=2; plural=(n != 1);' },
};
const SOURCE_LANG = 'cs';

// ---------- vytažení textů z kódu ----------

function files(dir, re = /\.(svelte|ts)$/) {
  return readdirSync(dir)
    .sort()
    .flatMap((f) => {
      const p = join(dir, f);
      if (statSync(p).isDirectory()) return f === 'target' || f === 'node_modules' ? [] : files(p, re);
      return re.test(f) && !f.endsWith('.d.ts') ? [p] : [];
    });
}

/** Řetězcový literál od pozice `i` (uvozovka); vrací [text, konec] nebo null. */
function literal(src, i) {
  const q = src[i];
  if (q !== "'" && q !== '"' && q !== '`') return null;
  let out = '';
  for (let j = i + 1; j < src.length; j++) {
    const c = src[j];
    if (c === '\\') {
      const n = src[++j];
      out += n === 'n' ? '\n' : n === 't' ? '\t' : n;
    } else if (c === q) {
      return [out, j + 1];
    } else if (q === '`' && c === '$' && src[j + 1] === '{') {
      return null; // šablona s proměnnou: text musí být pevný, hodnoty jdou přes parametry {jméno}
    } else {
      out += c;
    }
  }
  return null;
}

const skipWs = (s, i) => {
  while (/\s/.test(s[i])) i++;
  return i;
};

const CALLS = { t: ['id'], tn: ['id', 'plural'], tc: ['ctx', 'id'], tcn: ['ctx', 'id', 'plural'] };
const CALL_RE = /(?<![\w$.])(tcn|tc|tn|t)\(/g;
/** tr!("…") nebo tr!("kontext", "…") v Rustu; řetězec bez escape mimo \" a \\. */
const TR_RE = /(?<![\w])tr!\(\s*"((?:[^"\\]|\\.)*)"\s*(?:,\s*"((?:[^"\\]|\\.)*)"\s*)?\)/g;
const TR_ANY = /(?<![\w])tr!\(/g;
/** trf!("šablona {jméno}", …): zpráva s hodnotami; formát {v:.1} se v katalogu zkrátí na {v}. */
const TRF_RE = /(?<![\w])trf!\(\s*"((?:[^"\\]|\\.)*)"\s*[,)]/g;
const TRF_ANY = /(?<![\w])trf!\(/g;
const unescapeRs = (s) => s.replace(/\\(.)/g, (_, c) => (c === 'n' ? '\n' : c));

export function extract() {
  const entries = new Map(); // klíč ctx\u0004id → { ctx, id, plural, refs }
  const errors = [];
  for (const file of files(SRC)) {
    if (file.endsWith(join('lib', 'i18n.svelte.ts'))) continue;
    const src = readFileSync(file, 'utf8');
    const ref = relative(root, file);
    for (const m of src.matchAll(CALL_RE)) {
      const args = CALLS[m[1]];
      let i = m.index + m[0].length;
      const got = {};
      let ok = true;
      for (const [k, name] of args.entries()) {
        i = skipWs(src, i);
        const lit = literal(src, i);
        if (!lit) {
          ok = false;
          break;
        }
        got[name] = lit[0];
        i = skipWs(src, lit[1]);
        if (k < args.length - 1 || m[1].endsWith('n')) {
          if (src[i] !== ',') {
            ok = false;
            break;
          }
          i++;
        }
      }
      if (!ok) {
        const line = src.slice(0, m.index).split('\n').length;
        errors.push(`${ref}:${line}: ${m[1]}() potřebuje pevný text v uvozovkách (hodnoty přes parametry {jméno})`);
        continue;
      }
      add(got, ref);
    }
  }
  for (const dir of RUST) {
    if (!existsSync(dir)) {
      errors.push(`chybí ${relative(root, dir)}: texty ze serveru (tr!) se hledají v Rust zdrojích`);
      continue;
    }
    for (const file of files(dir, /\.rs$/)) {
      const raw = readFileSync(file, 'utf8');
      if (!raw.includes('tr!(') && !raw.includes('trf!(')) continue;
      // komentáře (i dokumentační) se nečtou: řádky začínající // vyprázdnit, čísla řádků zůstanou
      const src = raw.replace(/^[ \t]*\/\/.*$/gm, '');
      const ref = relative(join(root, '..'), file);
      const ok = new Set();
      for (const m of src.matchAll(TR_RE)) {
        ok.add(m.index);
        const [a, b] = [unescapeRs(m[1]), m[2] === undefined ? undefined : unescapeRs(m[2])];
        add(b === undefined ? { id: a } : { ctx: a, id: b }, ref);
      }
      for (const m of src.matchAll(TRF_RE)) {
        ok.add(m.index);
        const line = src.slice(0, m.index).split('\n').length;
        const raw = unescapeRs(m[1]);
        if (/\{\d*(:[^}]*)?\}/.test(raw.replace(/\{\{|\}\}/g, ''))) errors.push(`${ref}:${line}: trf!() potřebuje pojmenované parametry {jméno}`);
        else if (/\}\{/.test(raw)) errors.push(`${ref}:${line}: trf!(): dva parametry hned za sebou nejdou rozlišit`);
        else add({ id: raw.replace(/\{(\w+):[^}]*\}/g, '{$1}').replace(/\{\{/g, '{').replace(/\}\}/g, '}') }, ref);
      }
      for (const re of [TR_ANY, TRF_ANY]) {
        for (const m of src.matchAll(re)) {
          if (ok.has(m.index)) continue;
          const line = src.slice(0, m.index).split('\n').length;
          errors.push(`${ref}:${line}: tr!() / trf!() potřebuje pevný text v uvozovkách`);
        }
      }
    }
  }
  return { entries, errors };

  function add(got, ref) {
    const ctx = got.ctx ?? '';
    const key = ctx + '\u0004' + got.id;
    const e = entries.get(key);
    if (e) {
      if ((e.plural ?? null) !== (got.plural ?? null)) errors.push(`${ref}: „${got.id}“ má jinde jiný tvar množného čísla`);
      if (!e.refs.includes(ref)) e.refs.push(ref);
    } else {
      entries.set(key, { ctx, id: got.id, plural: got.plural, refs: [ref] });
    }
  }
}

// ---------- .po ----------

function header(lang) {
  return {
    'Content-Type': 'text/plain; charset=UTF-8',
    'Content-Transfer-Encoding': '8bit',
    Language: lang ?? '',
    'Plural-Forms': lang ? LANGS[lang].plural : 'nplurals=2; plural=(n != 1);',
  };
}

function nplurals(lang) {
  return Number(LANGS[lang].plural.match(/nplurals=(\d+)/)[1]);
}

function readPo(lang) {
  const p = join(LOCALE, `${lang}.po`);
  return existsSync(p) ? gettext.po.parse(readFileSync(p)) : null;
}

function writePo(path, lang, entries, old) {
  const translations = { '': { '': { msgid: '', msgstr: [''] } } };
  for (const e of entries.values()) {
    const prev = old?.translations[e.ctx]?.[e.id];
    const n = lang ? (e.plural ? nplurals(lang) : 1) : e.plural ? 2 : 1;
    let msgstr = Array.from({ length: n }, (_, i) => prev?.msgstr?.[i] ?? '');
    // změnil se plurál v kódu: starý překlad už nesedí
    if (prev && (prev.msgid_plural ?? null) !== (e.plural ?? null)) msgstr = msgstr.map(() => '');
    (translations[e.ctx] ??= {})[e.id] = {
      ...(e.ctx ? { msgctxt: e.ctx } : {}),
      msgid: e.id,
      ...(e.plural ? { msgid_plural: e.plural } : {}),
      msgstr,
      comments: { reference: e.refs.join('\n'), ...(prev?.comments?.translator ? { translator: prev.comments.translator } : {}) },
    };
  }
  const po = gettext.po.compile({ charset: 'utf-8', headers: header(lang), translations }, { foldLength: 0, sort: false });
  writeFileSync(path, po);
}

/** Zástupné hodnoty {jméno} v textu. */
const placeholders = (s) => [...s.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort().join(',');

export function check(entries) {
  const problems = [];
  for (const lang of Object.keys(LANGS)) {
    const po = readPo(lang);
    if (!po) {
      problems.push(`chybí locale/${lang}.po`);
      continue;
    }
    for (const e of entries.values()) {
      const tr = po.translations[e.ctx]?.[e.id];
      const name = (e.ctx ? `[${e.ctx}] ` : '') + `„${e.id}“`;
      if (!tr) {
        problems.push(`${lang}.po: chybí ${name} (spusť npm run i18n)`);
        continue;
      }
      const need = lang !== SOURCE_LANG || e.plural;
      const strs = tr.msgstr ?? [];
      if (need && (strs.length < (e.plural ? nplurals(lang) : 1) || strs.some((s) => !s))) {
        problems.push(`${lang}.po: nepřeloženo ${name}`);
        continue;
      }
      const want = placeholders(e.id);
      for (const s of strs) if (s && placeholders(s) !== want) problems.push(`${lang}.po: ${name} má jiné zástupné hodnoty než originál`);
    }
    for (const [ctx, msgs] of Object.entries(po.translations)) {
      for (const id of Object.keys(msgs)) {
        if (id && !entries.has(ctx + '\u0004' + id)) problems.push(`${lang}.po: „${id}“ už v kódu není (spusť npm run i18n)`);
      }
    }
  }
  return problems;
}

// ---------- příkaz ----------

const cmd = process.argv[2];
if (cmd === 'extract' || cmd === 'check') {
  const { entries, errors } = extract();
  if (errors.length) {
    console.error(errors.join('\n'));
    process.exit(1);
  }
  if (cmd === 'extract') {
    writePo(join(LOCALE, 'messages.pot'), null, entries, null);
    for (const lang of Object.keys(LANGS)) writePo(join(LOCALE, `${lang}.po`), lang, entries, readPo(lang));
    console.log(`texty: ${entries.size}, zapsáno do locale/`);
  }
  const problems = check(entries);
  if (problems.length) {
    console.error(problems.join('\n'));
    if (cmd === 'check') process.exit(1);
  } else if (cmd === 'check') {
    console.log(`překlady v pořádku (${entries.size} textů, ${Object.keys(LANGS).join(', ')})`);
  }
}
