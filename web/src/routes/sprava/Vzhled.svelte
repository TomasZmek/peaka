<script lang="ts">
  // Nastavení → Vzhled (#236): živý přehled systému vzhledu: režim, barvy, písmo, mezery, komponenty a grafy.
  // Popis pravidel: docs/DESIGN.md. Stránka nemá data, jen ukazuje tokeny z app.css a komponenty z lib/ui.
  import { t } from '../../lib/i18n.svelte';
  import { theme, setMode } from '../../lib/theme.svelte';
  import { PageHeader, Card, Stat, Button, Badge, Field, Notice, Empty, Segmented, Skeleton, Toast, Sheet } from '../../lib/ui';
  import SettingsTabs from '../../components/SettingsTabs.svelte';
  import TrendChart from '../../components/TrendChart.svelte';

  type Mode = 'system' | 'light' | 'dark';
  let mode = $state<Mode>(theme.mode as Mode);
  let seg = $state('beh');
  let busy = $state(false);
  let toast = $state(false);
  let sheet = $state(false);

  // hodnoty tokenů se přečtou z CSS (po přepnutí režimu znovu)
  let tick = $state(0);
  const val = (name: string) => {
    void tick;
    return getComputedStyle(document.documentElement).getPropertyValue(name).trim();
  };
  function changeMode(m: Mode) {
    setMode(m);
    requestAnimationFrame(() => tick++);
  }

  const swatches: { title: string; items: [string, string][] }[] = [
    {
      title: t('Plochy a text'),
      items: [
        ['--bg', t('pozadí stránky')],
        ['--surface', t('karta')],
        ['--surface-2', t('vnořená plocha')],
        ['--surface-3', t('najetí myší')],
        ['--line', t('okraj')],
        ['--text', t('text')],
        ['--text-2', t('text 2')],
        ['--muted', t('tlumený text')],
      ],
    },
    {
      title: t('Tóny'),
      items: [
        ['--accent', t('hlavní akce, značka')],
        ['--info', t('odkazy, informace')],
        ['--ok', t('splněno, v pořádku')],
        ['--warn', t('pozor')],
        ['--bad', t('chyba, vynecháno')],
      ],
    },
    {
      title: t('Veličiny v grafech'),
      items: [
        ['--c-pace', t('tempo, objem')],
        ['--c-hr', t('tep')],
        ['--c-elev', t('převýšení')],
        ['--c-cadence', t('kadence')],
        ['--c-vo2', t('VO2max')],
        ['--c-hrv', 'HRV'],
        ['--c-sleep', t('spánek')],
        ['--c-energy', 'Body battery'],
      ],
    },
    {
      title: t('Tepové zóny'),
      items: [
        ['--z1', 'Z1'],
        ['--z2', 'Z2'],
        ['--z3', 'Z3'],
        ['--z4', 'Z4'],
        ['--z5', 'Z5'],
      ],
    },
  ];
  const type: [string, string][] = [
    ['--fs-3xl', t('Nadpis stránky')],
    ['--fs-2xl', t('Velký ukazatel')],
    ['--fs-xl', t('Hodnota ukazatele')],
    ['--fs-lg', t('Nadpis karty')],
    ['--fs-base', t('Běžný text')],
    ['--fs-md', t('Tlačítka a formuláře')],
    ['--fs-sm', t('Sekundární text, tabulky')],
    ['--fs-xs', t('Pomocný text, legendy')],
  ];
  const space = ['--sp-1', '--sp-2', '--sp-3', '--sp-4', '--sp-5', '--sp-6', '--sp-8', '--sp-10'];
  const radii = ['--r-xs', '--r-sm', '--r-md', '--r-lg', '--r-xl'];
  const demo = Array.from({ length: 12 }, (_, i) => ({ x: `2026-${String(i + 1).padStart(2, '0')}-01`, y: 150 + Math.round(40 * Math.sin(i / 1.7) + i * 4) }));
  const month = (x: string) => x.slice(5, 7);
</script>

<SettingsTabs />
<PageHeader title={t('Vzhled')} subtitle={t('Systém vzhledu: barvy, písmo, mezery a společné prvky, ze kterých se skládají všechny stránky. Popis pravidel je v docs/DESIGN.md.')}>
  {#snippet actions()}
    <Segmented
      label={t('Režim')}
      bind:value={mode}
      onchange={changeMode}
      options={[
        { value: 'system', label: t('Podle systému'), icon: 'monitor' },
        { value: 'light', label: t('Světlý'), icon: 'sun' },
        { value: 'dark', label: t('Tmavý'), icon: 'moon' },
      ]}
    />
  {/snippet}
</PageHeader>

<div class="ui-stack">
  <Card title={t('Barvy')} sub={t('Sémantické tokeny: stránky nepoužívají barvy natvrdo. Tmavý režim má vlastní odstíny, ne převrácené.')}>
    <div class="groups">
      {#each swatches as g (g.title)}
        <div>
          <h3>{g.title}</h3>
          <ul class="sw">
            {#each g.items as [name, desc] (name)}
              <li>
                <span class="chip" style:background={`var(${name})`}></span>
                <span><code>{name}</code><small>{desc} · {val(name)}</small></span>
              </li>
            {/each}
          </ul>
        </div>
      {/each}
    </div>
  </Card>

  <div class="two">
    <Card title={t('Písmo')} sub={t('Inter pro text, Space Grotesk pro nadpisy a čísla (stejně široké číslice).')}>
      <ul class="type">
        {#each type as [name, desc], i (name)}
          <li>
            <span class={['sample', { num: i < 4 }]} style:font-size={`var(${name})`}>{desc}</span>
            <code>{name}</code>
          </li>
        {/each}
      </ul>
    </Card>
    <Card title={t('Mezery a zaoblení')} sub={t('Mezery jsou násobky 4 px. Karty mají zaoblení 16 px, tlačítka a pole 10 px.')}>
      <ul class="space">
        {#each space as name (name)}
          <li><span class="bar" style:width={`var(${name})`}></span><code>{name}</code><small>{val(name)}</small></li>
        {/each}
      </ul>
      <div class="radii">
        {#each radii as name (name)}
          <div><span class="box" style:border-radius={`var(${name})`}></span><code>{name}</code></div>
        {/each}
      </div>
    </Card>
  </div>

  <Card title={t('Tlačítka')} sub={t('Hlavní akce (oranžová) je na obrazovce nejvýš jedna. Ostatní jsou obyčejná, méně důležitá průhledná.')}>
    <div class="ui-row">
      <Button variant="primary" icon="plus">{t('Hlavní akce')}</Button>
      <Button>{t('Obyčejné')}</Button>
      <Button variant="ghost">{t('Průhledné')}</Button>
      <Button variant="danger" icon="trash-2">{t('Smazat')}</Button>
      <Button icon="refresh-cw" label={t('Jen ikona')} />
      <Button {busy} onclick={() => ((busy = true), setTimeout(() => (busy = false), 1500))}>{t('Pracuje…')}</Button>
      <Button disabled>{t('Nedostupné')}</Button>
    </div>
    <div class="ui-row gap">
      <Button size="sm" variant="primary">{t('Malé')}</Button>
      <Button size="sm">{t('Malé')}</Button>
      <Button size="sm" variant="ghost" icon="pencil">{t('Upravit')}</Button>
      <Button size="sm" icon="copy" label={t('Kopírovat')} />
    </div>
  </Card>

  <div class="two">
    <Card title={t('Ukazatele')} sub={t('Popisek, hodnota s jednotkou a poznámka. Barva poznámky nese stav jen spolu s textem.')}>
      <div class="ui-grid" style="--min: 150px">
        <Stat label={t('Tento týden')} value="42,5" unit="km" note={t('3 z 5 tréninků')} />
        <Stat label="VO2max" value="54" note={t('+1 za 3 měsíce')} tone="ok" />
        <Stat label={t('Poměr zátěže')} value="1,42" note={t('roste rychle')} tone="warn" highlight />
      </div>
    </Card>
    <Card title={t('Štítky')} sub={t('Stav nebo kategorie, vždy s textem.')}>
      <div class="ui-row">
        <Badge>{t('neutrální')}</Badge>
        <Badge tone="accent">{t('plán')}</Badge>
        <Badge tone="info" dot>{t('naplánováno')}</Badge>
        <Badge tone="ok" icon="check">{t('splněno')}</Badge>
        <Badge tone="warn">{t('ke kontrole')}</Badge>
        <Badge tone="bad">{t('vynecháno')}</Badge>
      </div>
      <div class="gap">
        <Segmented label={t('Typ')} bind:value={seg} options={[{ value: 'vse', label: t('Vše') }, { value: 'beh', label: t('Běh') }, { value: 'kolo', label: t('Kolo') }]} />
      </div>
    </Card>
  </div>

  <Card title={t('Upozornění')}>
    <div class="ui-stack">
      <Notice tone="info">{t('Informace: co se děje a proč.')}</Notice>
      <Notice tone="ok">{t('Uloženo.')}</Notice>
      <Notice tone="warn" title={t('Pozor')}>{t('Něco potřebuje kontrolu, ale aplikace funguje dál.')}</Notice>
      <Notice tone="bad">{t('Chyba: co se nepovedlo a co s tím.')}</Notice>
      <div class="ui-row"><Button onclick={() => (toast = true)}>{t('Ukázat potvrzení')}</Button><Button onclick={() => (sheet = true)}>{t('Ukázat spodní list')}</Button></div>
    </div>
  </Card>
  <Sheet bind:open={sheet} title={t('Spodní list')}>
    <p class="muted">{t('Na telefonu vyjede zespodu na dosah palce, na širší obrazovce je uprostřed. Zavřeš ho stažením dolů, Escape nebo klepnutím mimo.')}</p>
  </Sheet>
  {#if toast}
    <Toast message={t('Přesunuto na čtvrtek')} tone="ok" action={t('Zpět')} onaction={() => (toast = false)} ondismiss={() => (toast = false)} />
  {/if}

  <div class="two">
    <Card title={t('Formuláře')}>
      <div class="form">
        <Field label={t('Název')} hint={t('Nápověda pod polem')}><input class="input" placeholder={t('např. Dlouhý běh')} /></Field>
        <Field label={t('Typ')}><select class="input"><option>{t('Běh')}</option><option>{t('Kolo')}</option></select></Field>
        <Field label={t('Vzdálenost')} error={t('Zadej číslo')} required><input class="input" value="abc" aria-invalid="true" /></Field>
        <Field label={t('Poznámka')} wide><textarea class="input" rows="2"></textarea></Field>
        <label class="check"><input type="checkbox" checked /> {t('Zaškrtávací pole')}</label>
      </div>
    </Card>
    <Card title={t('Prázdný stav a načítání')}>
      <Empty title={t('Zatím nic')} icon="inbox">{t('Krátce, proč tu nic není a co s tím.')}{#snippet action()}<Button size="sm" variant="primary" icon="plus">{t('Přidat')}</Button>{/snippet}</Empty>
      <Skeleton lines={3} />
    </Card>
  </div>

  <div class="two">
    <Card title={t('Tabulka')} flush>
      <table class="tbl">
        <thead><tr><th>{t('Datum')}</th><th>{t('Trénink')}</th><th class="num">km</th><th>{t('Stav')}</th></tr></thead>
        <tbody>
          <tr><td>12. 1.</td><td>{t('Volný běh')}</td><td class="num">9,2</td><td><Badge tone="ok">{t('splněno')}</Badge></td></tr>
          <tr><td>14. 1.</td><td>{t('Intervaly')}</td><td class="num">11,0</td><td><Badge tone="info">{t('naplánováno')}</Badge></td></tr>
          <tr><td>15. 1.</td><td>{t('Posilování')}</td><td class="num">–</td><td><Badge tone="bad">{t('vynecháno')}</Badge></td></tr>
        </tbody>
      </table>
    </Card>
    <Card title={t('Grafy')} sub={t('Tlumená mřížka a osy, barva patří veličině. Najetí myší ukáže hodnotu.')}>
      <TrendChart label={t('Ukázka')} points={demo} kind="bar" xfmt={month} height={150} />
      <div class="zones" aria-label={t('Tepové zóny')}>
        {#each ['--z1', '--z2', '--z3', '--z4', '--z5'] as z, i (z)}<span style:background={`var(${z})`} style:flex={[1, 3, 2, 1, 0.5][i]}>Z{i + 1}</span>{/each}
      </div>
    </Card>
  </div>
</div>

<style>
  .groups {
    display: grid;
    gap: var(--sp-6);
    grid-template-columns: repeat(auto-fill, minmax(min(100%, 260px), 1fr));
  }
  h3 {
    margin-bottom: var(--sp-3);
    font-size: var(--fs-sm);
    color: var(--muted);
  }
  .sw {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
  }
  .sw li,
  .space li {
    display: flex;
    align-items: center;
    gap: var(--sp-3);
  }
  .sw li > span:last-child {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .chip {
    flex: none;
    width: 36px;
    height: 36px;
    border-radius: var(--r-sm);
    border: 1px solid var(--line);
  }
  code {
    font-size: var(--fs-xs);
    color: var(--text-2);
  }
  small {
    color: var(--muted);
    font-size: var(--fs-xs);
  }
  .two {
    display: grid;
    gap: var(--sp-4);
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 420px), 1fr));
  }
  .type,
  .space {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
  }
  .type li {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: var(--sp-3);
    border-bottom: 1px solid var(--line-soft);
    padding-bottom: var(--sp-2);
  }
  .sample {
    line-height: var(--lh-tight);
  }
  .sample.num {
    font-weight: var(--fw-semibold);
  }
  .bar {
    height: 12px;
    border-radius: var(--r-xs);
    background: var(--accent);
  }
  .space code {
    width: 60px;
  }
  .radii {
    display: flex;
    gap: var(--sp-4);
    flex-wrap: wrap;
    margin-top: var(--sp-5);
  }
  .radii div {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: var(--sp-1);
  }
  .box {
    width: 52px;
    height: 52px;
    background: var(--accent-soft);
    border: 1px solid var(--accent-line);
  }
  .gap {
    margin-top: var(--sp-4);
  }
  .form {
    display: grid;
    gap: var(--sp-4);
    grid-template-columns: repeat(auto-fill, minmax(min(100%, 180px), 1fr));
  }
  .check {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    font-size: var(--fs-md);
  }
  .zones {
    display: flex;
    gap: 2px;
    margin-top: var(--sp-4);
    height: 22px;
    border-radius: var(--r-xs);
    overflow: hidden;
  }
  .zones span {
    display: grid;
    place-items: center;
    color: #fff;
    font-size: var(--fs-2xs);
    font-weight: var(--fw-bold);
    text-shadow: 0 1px 1px rgb(0 0 0 / 0.25);
  }
</style>
