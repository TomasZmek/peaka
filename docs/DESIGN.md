# Systém vzhledu

Jak vypadá webová aplikace Peaka (`web/`) a z čeho se skládá (#75, #236). Živý přehled všech tokenů a komponent
je v aplikaci: **Nastavení → Vzhled** (`/app/vzhled`), ve světlém i tmavém režimu.

<img src="design/vzhled.png" alt="Stránka Nastavení → Vzhled: barvy, písmo, mezery, tlačítka, ukazatele, štítky, upozornění, formuláře, tabulka a grafy" width="720">

## Zásady

- **Klid a čitelnost.** Bílé karty na šedém pozadí, tlumené okraje, jedna barva značky (oranžová). Barva nese
  význam (stav, veličina), ne ozdobu.
- **Čísla jsou hlavní.** Hodnoty ukazatelů a nadpisy používají Space Grotesk se stejně širokými číslicemi,
  text Inter. Jednotka je menší a tlumená vedle čísla.
- **Jedna hlavní akce na obrazovce** (oranžové tlačítko). Ostatní akce jsou obyčejné nebo průhledné.
- **Stav nikdy jen barvou.** Štítky, poznámky ukazatelů a upozornění mají vždy text (a ikonu tam, kde je
  místo). Totéž grafy: zóny mají popisek Z1–Z5, veličina má nadpis.
- **Tmavý režim je navržený, ne převrácený.** Každý token má vlastní tmavý odstín (`:root[data-theme='dark']`).
- **Stránky neurčují barvy ani velikosti písma.** Berou tokeny a komponenty; vlastní CSS stránky řeší rozvržení
  (mřížka, pořadí, zalomení na telefonu).

## Tokeny (`web/src/app.css`)

| Skupina | Tokeny | Poznámka |
|---|---|---|
| Písmo | `--fs-2xs` 11 · `--fs-xs` 12 · `--fs-sm` 13 · `--fs-md` 14 · `--fs-base` 15 · `--fs-lg` 17 · `--fs-xl` 22 · `--fs-2xl` 28 · `--fs-3xl` 34 px | jiné velikosti nepoužívat |
| Řez | `--fw-normal` · `--fw-medium` · `--fw-semibold` · `--fw-bold` | |
| Mezery | `--sp-1` 4 · `--sp-2` 8 · `--sp-3` 12 · `--sp-4` 16 · `--sp-5` 20 · `--sp-6` 24 · `--sp-8` 32 · `--sp-10` 40 · `--sp-12` 48 px | násobky 4 px |
| Zaoblení | `--r-xs` 6 · `--r-sm` 10 (tlačítka, pole) · `--r-md` 12 · `--r-lg` 16 (karty) · `--r-xl` 22 · `--r-full` | |
| Plochy | `--bg` · `--surface` (karta) · `--surface-2` (vnořená) · `--surface-3` (najetí) | |
| Čáry | `--line` · `--line-soft` · `--line-strong` | |
| Text | `--text` · `--text-2` · `--muted` · `--faint` | |
| Tóny | `--accent` · `--info` · `--ok` · `--warn` · `--bad`, každý s `-soft` (pozadí) a `-line` (okraj) | accent = značka a hlavní akce |
| Grafy | `--chart-grid` · `--chart-axis` · `--chart-text` · `--chart-band` | mřížka a osy tlumené |
| Kategorie | `--cat-1` … `--cat-8` | stálé barvy kategorií (náklady) v pevném pořadí ověřeném na barvoslepost; barva patří kategorii, ne velikosti |
| Veličiny | `--c-pace` tempo, objem · `--c-hr` tep · `--c-elev` převýšení · `--c-cadence` kadence · `--c-vo2` · `--c-hrv` · `--c-sleep` · `--c-energy` body battery · `--c-load` zátěž · `--c-plan` plán | stejná veličina = stejná barva na všech stránkách |
| Zóny | `--z1` … `--z5` | zavedené barvy (šedá, modrá, zelená, oranžová, červená), vždy s popiskem |
| Ostatní | `--control-h` 40 / `--control-h-sm` 32 · `--shadow` · `--shadow-2` · `--shadow-3` · `--focus` · `--dur` · `--ease` | |

Starší názvy `--radius`, `--radius-sm` a `--gap` zůstávají jako aliasy.

## Komponenty (`web/src/lib/ui/`)

```svelte
import { PageHeader, Card, Stat, Button, Badge, Field, Notice, Empty, Segmented, Skeleton, Toast, Sheet } from '../lib/ui';
```

| Komponenta | Kdy | Hlavní vlastnosti |
|---|---|---|
| `PageHeader` | nahoře na každé stránce | `title`, `subtitle` nebo snippet `meta`, `eyebrow`, `back`, snippety `icon`, `actions` |
| `Card` | každý blok obsahu | `title`, `sub`, snippet `actions`, `flush` (tabulka, mapa až k okraji) |
| `Stat` | jedna hodnota s popiskem | `label`, `value`, `unit`, `note`, `tone`, `size`, `href`, `plain` (uvnitř jiné karty), `highlight`; obsah mezi hodnotou a poznámkou (např. pruh plnění) jako children |
| `Button` | akce | `variant` primary / secondary / ghost / danger, `size` md / sm, `icon`, `href`, `busy`, `label` (jen ikona) |
| `Badge` | stav, kategorie | `tone`, `icon`, `dot` |
| `Field` | pole formuláře | `label`, `hint`, `error`, `required`, `wide`; uvnitř `<input class="input">`, `select`, `textarea` |
| `Notice` | upozornění v obsahu | `tone` info / ok / warn / bad / accent, `title`, snippet `actions` |
| `Toast` | krátké potvrzení akce dole na obrazovce, s možností ji vrátit | `message`, `note`, `tone`, `action` + `onaction` (např. **Zpět**), `ondismiss`, `timeout` (výchozí 8 s, najetí myší ho zastaví) |
| `Sheet` | spodní list: výběr, nabídka, krátký formulář; na telefonu zespodu, na desktopu dialog uprostřed | `bind:open` nebo `open` + `onclose`, `title`; zavře ho Escape, klepnutí mimo nebo stažení dolů |
| `FileDrop` | nahrání souboru: přetažení myší (drag & drop) i kliknutí / výběr na telefonu; soubor puštěný vedle oblasti prohlížeč neotevře | `label`, `hint`, `accept`, `multiple`, `disabled`, `onfiles(files)` |
| `Empty` | prázdný seznam, chybějící data | `title`, `icon`, text, snippet `action` |
| `Segmented` | přepínač jedné volby (filtr, rok, režim) | `options` (`value`, `label`, ikona `icon` z Lucide nebo vlastní cesta `path`), `bind:value` nebo `onchange`, `label` |
| `Skeleton` | načítání | `lines` nebo `width` × `height`; místo celé stránky `<Skeleton height="400px" />` |

Pod komponentami jsou globální třídy (`.card`, `.btn`, `.btn-primary`, `.badge-ok`, `.input`, `.f`, `.tbl`,
`.notice-warn`, `.ui-grid`, `.ui-stack`, `.ui-row`, `.label`, `.muted`, `.tone-ok`…), takže jde použít i prostý
HTML prvek, když komponenta nesedí (např. `<a class="btn">` v cizím seznamu). `.ui-grid` skládá karty podle šířky,
nejmenší šířku karty určí `--min` (`style="--min: 200px"`).

## Grafy

- Jedna osa y; dvě veličiny s jiným měřítkem = dva grafy.
- Mřížka `--chart-grid`, osy a popisky `--chart-text` v `--fs-2xs`, barva čáry nebo sloupce podle veličiny (`--c-*`).
- Najetí myší ukáže hodnotu (svislá čára a popisek); popisek je text, ne barva veličiny.
- Sloupce zaoblené nahoře, mezi sloupci mezera; pásmo normálu `--chart-band`.
- Zóny v pevném pořadí Z1–Z5 s popiskem.
- Kategorie (`--cat-N`): skládané sloupce se 2px mezerou, legenda u grafu, klik na kategorii filtruje; pod grafem tabulka pro čtečky.

## Rozvržení

- Obsah do šířky `--content-max` (1280 px), na telefonu (do 720 px) menší nadpis a karty pod sebou.
- Mezi kartami `--sp-4`, uvnitř karty `--sp-5`, pod hlavičkou stránky `--sp-6`.
- Delší text do šířky `--prose-max` (72 znaků).

### Telefon (#256)

Rozvržení se navrhuje nejdřív pro telefon (390 px), desktop je jeho rozšíření.

- Do 860 px je hlavní navigace ve **spodní liště** (`components/BottomNav.svelte`): Přehled, Kalendář, Aktivity,
  Analýza a Víc. Analýza a Víc otevřou `Sheet`. Postranní menu je jen na širší obrazovce, nahoře zůstane logo.
- Akce na dosah palce: dialogy na telefonu vyjíždějí zespodu (`Sheet`, dialog plánu), hlavní akce stránky dole nebo
  na konci obsahu.
- Dotykové cíle aspoň 44 px: na dotykovém displeji (`pointer: coarse`) mají `--control-h` 44 px a `--control-h-sm`
  40 px, položky seznamů v listu 48 px.
- Bezpečné okraje: aplikace jde pod výřez a domovskou lištu iPhonu (`viewport-fit=cover`), pevné prvky u okraje
  přičítají `env(safe-area-inset-*)`. Obsah má dole místo pro lištu (88 px + okraj).
- Přehled na telefonu začíná tím, co mám dnes: karta Dnes v plánu, rychlý zápis (aktivita, výdaj, vážení), check-in.
- Bez spojení ukáže aplikace pruh „Bez spojení: data z …“ a skryje zápisy, které by se neuložily.
- Kontrola: snímky 390 px (telefon) a 768 px (tablet), světlý i tmavý vzhled.

## Nová stránka

1. `PageHeader` s nadpisem a jednou větou, k čemu stránka je.
2. Obsah v `Card`, ukazatele `Stat`, stav `Badge`, upozornění `Notice`, nic tu není → `Empty`.
3. Texty přes `t()` (docs/TECHNICAL.md, Překlady), čísla a data přes `lib/format.ts`.
4. Vlastní `<style>` jen na rozvržení; barvy, písmo, mezery a zaoblení z tokenů.
5. Zkontrolovat v Nastavení → Vzhled, že nic nechybí, a stránku projít ve světlém, tmavém režimu a na telefonu.
