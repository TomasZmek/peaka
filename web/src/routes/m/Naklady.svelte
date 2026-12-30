<script lang="ts">
  // Náklady (#255): souhrn, měsíce po kategoriích nebo průběh roku proti loňsku, rozdělení podle kategorií
  // (klik = filtr), cena tréninku, seznam všech výdajů roku s filtrem a hledáním, úprava ručních výdajů (#254).
  import { Badge, Button, Card, Empty, Field, Notice, PageHeader, Segmented, Skeleton, Stat } from '../../lib/ui';
  import { locale, t, tn, ts } from '../../lib/i18n.svelte';
  import { get, post, put, del } from '../../lib/api';
  import { route, navigate, link } from '../../lib/router.svelte';
  import { num, dm, money } from '../../lib/format';
  import CostChart from '../../components/CostChart.svelte';
  import TrendChart from '../../components/TrendChart.svelte';

  type Row = { key: string; label: string; slot: number; months: number[]; total: number };
  type Item = {
    id: string;
    date: string;
    category: string;
    label: string;
    slot: number;
    amount: number;
    currency: string;
    note: string;
    source: string;
    editable: boolean;
    unpaid: boolean;
  };
  type Data = {
    year: number;
    years: number[];
    year_totals: [number, number][];
    currency: string;
    total: number;
    prev_total: number;
    to_date: number;
    prev_to_date: number;
    unpaid: number;
    other_currency: number;
    months: number[];
    prev_months: number[];
    categories: Row[];
    items: Item[];
    manual_categories: [string, string][];
    training: { km: number; runs: number; races: number; race_costs: number };
    can_write: boolean;
  };

  const rok = $derived(new URLSearchParams(route.search).get('rok') ?? '');
  let data = $state<Data | null>(null);
  let error = $state('');
  let reload = $state(0);
  $effect(() => {
    void reload;
    const r = rok;
    get<Data>('/m/costs/data' + (r ? '?rok=' + r : ''))
      .then((d) => {
        data = d;
        error = '';
        // rychlý zápis z Přehledu (#256): /app/m/costs?novy=1 rovnou otevře formulář
        if (d.can_write && new URLSearchParams(route.search).has('novy') && !formOpen) openNew();
      })
      .catch((e) => (error = e.message));
  });

  // částky v měně sportovce (nastavení modulu, #225)
  const cur = (v: number, digits = 0) => money(v, data?.currency ?? 'CZK', digits);
  const monthNames = $derived(Array.from({ length: 12 }, (_, i) => new Date(2026, i, 15).toLocaleDateString(locale(), { month: 'short' }).replace('.', '')));
  const monthLong = (m: number) => new Date(2026, m, 15).toLocaleDateString(locale(), { month: 'long' });
  const today = new Date().toISOString().slice(0, 10);
  const thisYear = new Date().getFullYear();

  // souhrn
  const cats = $derived((data?.categories ?? []).map((c) => ({ ...c, label: ts(c.label) })));
  const ranked = $derived([...cats].sort((a, b) => b.total - a.total));
  const activeMonths = $derived(data ? (data.year === thisYear ? new Date().getMonth() + 1 : 12) : 12);
  const diff = $derived(data && data.prev_to_date > 0 ? (data.to_date - data.prev_to_date) / data.prev_to_date : null);
  const pct = (v: number) => (v > 0 ? '+' : '') + Math.round(v * 100) + ' %';

  // filtr kategorie (klik na pruh nebo segment) a měsíce; hledání v poznámce
  let focus = $state('');
  let month = $state<number | null>(null);
  let query = $state('');
  let mode = $state<'stack' | 'cumulative'>('stack');
  const items = $derived(
    (data?.items ?? []).filter(
      (i) =>
        (!focus || i.category === focus) &&
        (month == null || Number(i.date.slice(5, 7)) - 1 === month) &&
        (!query || (i.note + ' ' + ts(i.label)).toLowerCase().includes(query.toLowerCase())),
    ),
  );
  const groups = $derived.by(() => {
    const out: { m: number; sum: number; items: Item[] }[] = [];
    for (const i of items) {
      const m = Number(i.date.slice(5, 7)) - 1;
      let g = out[out.length - 1];
      if (!g || g.m !== m) out.push((g = { m, sum: 0, items: [] }));
      g.items.push(i);
      if (i.currency === data?.currency) g.sum += i.amount;
    }
    return out;
  });
  function toggle(key: string) {
    focus = focus === key ? '' : key;
  }

  // zápis a úprava ručního výdaje (#254)
  let f = $state({ date: today, category: 'vybaveni', amount: '', note: '' });
  let formOpen = $state(false);
  let formError = $state('');
  let editing = $state('');
  let form = $state<HTMLFormElement>();
  function openNew() {
    editing = '';
    formError = '';
    f = { date: today, category: f.category, amount: '', note: '' };
    formOpen = true;
  }
  function edit(e: Item) {
    editing = e.id;
    formError = '';
    f = { date: e.date, category: e.category, amount: String(e.amount), note: e.note };
    formOpen = true;
    queueMicrotask(() => {
      form?.scrollIntoView({ behavior: 'smooth', block: 'center' });
      form?.querySelector<HTMLInputElement>('input[inputmode="decimal"]')?.focus({ preventScroll: true });
    });
  }
  function cancel() {
    editing = '';
    formError = '';
    formOpen = false;
  }
  async function save(e: SubmitEvent) {
    e.preventDefault();
    formError = '';
    try {
      if (editing) await put('/m/costs/data/' + encodeURIComponent(editing), f);
      else await post('/m/costs/data', f);
      f = { date: today, category: f.category, amount: '', note: '' };
      editing = '';
      formOpen = false;
      reload++;
    } catch (err) {
      formError = (err as Error).message;
    }
  }
  async function remove(id: string) {
    if (!confirm(t('Smazat výdaj?'))) return;
    try {
      await del('/m/costs/data/' + encodeURIComponent(id));
      if (editing === id) cancel();
      reload++;
    } catch (err) {
      formError = (err as Error).message;
    }
  }
</script>

<PageHeader title={t('Náklady {rok}', { rok: data?.year ?? '' })} subtitle={t('Kolik stojí trénink: platby z tabulky trenérky a ručně zapsané výdaje.')}>
  {#snippet actions()}
    {#if data && data.years.length > 1}
      <Segmented label={t('Rok')} value={data.year} options={data.years.map((y) => ({ value: y, label: String(y) }))} onchange={(y) => navigate('/m/costs?rok=' + y, { replace: true, scroll: false })} />
    {/if}
    {#if data?.can_write}<Button variant="primary" icon="plus" onclick={openNew}>{t('Přidat výdaj')}</Button>{/if}
  {/snippet}
</PageHeader>

{#if error}
  <Notice tone="bad">{t('Náklady nejdou načíst: {chyba}', { chyba: error })}</Notice>
{:else if !data}
  <div aria-busy="true"><Skeleton height="400px" /></div>
{:else}
  {#if formOpen && data.can_write}
    <Card title={editing ? t('Upravit výdaj') : t('Nový výdaj')}>
      <form class="add" onsubmit={save} bind:this={form}>
        <Field label={t('Datum')} required><input class="input" type="date" bind:value={f.date} required /></Field>
        <Field label={t('Kategorie')}>
          <select class="input" bind:value={f.category}>{#each data.manual_categories as [k, l] (k)}<option value={k}>{ts(l)}</option>{/each}</select>
        </Field>
        <Field label={t('Částka ({mena})', { mena: data.currency })} required><input class="input" inputmode="decimal" bind:value={f.amount} required placeholder="0" /></Field>
        <Field label={t('Poznámka')}><input class="input" bind:value={f.note} maxlength="200" placeholder={t('např. boty')} /></Field>
        <div class="form-actions">
          <Button variant="primary" type="submit">{editing ? t('Uložit změny') : t('Zapsat')}</Button>
          <Button variant="ghost" type="button" onclick={cancel}>{t('Zrušit')}</Button>
        </div>
      </form>
      {#if formError}<p class="msg-err" role="alert">{formError}</p>{/if}
    </Card>
  {/if}

  <section class="ui-grid kpis" style="--min: 160px">
    <Stat
      label={data.year === thisYear ? t('Letos do dneška') : t('Celkem za rok')}
      value={cur(data.to_date)}
      note={diff == null ? '' : data.year === thisYear ? t('{zmena} proti loňsku ke stejnému dni', { zmena: pct(diff) }) : t('{zmena} proti loňsku', { zmena: pct(diff) })}
      tone={diff == null ? '' : diff > 0 ? 'warn' : 'ok'}
    />
    <Stat label={t('Průměr za měsíc')} value={cur(data.total / activeMonths)} note={data.prev_total ? t('loni {castka}', { castka: cur(data.prev_total / 12) }) : ''} />
    <Stat
      label={t('Největší kategorie')}
      value={ranked[0] && data.total ? Math.round((ranked[0].total / data.total) * 100) + ' %' : '–'}
      note={ranked[0] ? t('{kategorie} · {castka}', { kategorie: ranked[0].label, castka: cur(ranked[0].total) }) : ''}
    />
    <Stat label={t('Nezaplaceno podle tabulky')} value={cur(data.unpaid)} tone={data.unpaid > 0 ? 'warn' : ''} note={data.unpaid > 0 ? t('platby bez „zaplaceno“') : t('vše zaplaceno')} />
  </section>

  {#if cats.length}
    <div class="two">
      <Card title={mode === 'stack' ? t('Po měsících') : t('Průběh roku')} sub={mode === 'stack' ? t('Sloupce po kategoriích; najetím uvidíš částky.') : t('Součet od ledna, loňský rok čárkovaně.')}>
        {#snippet actions()}
          <Segmented
            label={t('Zobrazení')}
            bind:value={mode}
            options={[
              { value: 'stack', label: t('Měsíce') },
              { value: 'cumulative', label: t('Průběh') },
            ]}
          />
        {/snippet}
        <CostChart
          label={t('Náklady po měsících {rok}', { rok: data.year })}
          {cats}
          prev={data.prev_months}
          months={monthNames}
          {mode}
          upto={activeMonths}
          {focus}
          fmt={(v) => num(v)}
        />
        {#if mode === 'stack'}
          <ul class="legend" aria-label={t('Legenda')}>
            {#each cats as c (c.key)}
              <li><button class={{ off: focus && focus !== c.key }} onclick={() => toggle(c.key)} aria-pressed={focus === c.key}><i style:background="var(--cat-{c.slot + 1})"></i>{c.label}</button></li>
            {/each}
          </ul>
        {/if}
      </Card>

      <Card title={t('Podle kategorií')} sub={t('Klepnutím vyfiltruješ graf i seznam výdajů.')}>
        <ul class="bars">
          {#each ranked as c (c.key)}
            <li>
              <button class={{ on: focus === c.key, off: focus && focus !== c.key }} onclick={() => toggle(c.key)} aria-pressed={focus === c.key}>
                <span class="bar-head"
                  ><span class="name"><i style:background="var(--cat-{c.slot + 1})"></i>{c.label}</span><span
                    ><b class="num">{cur(c.total)}</b> <span class="share muted">{data.total ? Math.round((c.total / data.total) * 100) : 0} %</span></span
                  ></span
                >
                <span class="track"><span class="fill" style:width="{(c.total / ranked[0].total) * 100}%" style:background="var(--cat-{c.slot + 1})"></span></span>
              </button>
            </li>
          {/each}
        </ul>
      </Card>
    </div>

    {#if data.training.runs || data.training.races}
      <Card title={t('Kolik stojí trénink')} sub={t('Všechny výdaje roku vydělené během a závody v Peace.')}>
        <div class="ui-grid" style="--min: 140px">
          {#if data.training.km > 0}<Stat plain size="sm" label={t('Za kilometr')} value={cur(data.total / data.training.km, 1)} note={t('{km} km běhu', { km: num(data.training.km) })} />{/if}
          {#if data.training.runs}<Stat plain size="sm" label={t('Za trénink')} value={cur(data.total / data.training.runs)} note={tn('{n} běh', '{n} běhy', data.training.runs)} />{/if}
          {#if data.training.races}<Stat plain size="sm" label={t('Za závod')} value={cur(data.training.race_costs / data.training.races)} note={tn('startovné a cestovné · {n} závod', 'startovné a cestovné · {n} závody', data.training.races)} />{/if}
        </div>
      </Card>
    {/if}
  {:else}
    <Card><Empty compact icon="wallet" title={t('Za tento rok žádné výdaje. Platby přicházejí z tabulky trenérky (modul Tabulka), další přidáš tlačítkem Přidat výdaj.')} /></Card>
  {/if}

  <Card title={t('Výdaje')} sub={tn('{n} položka', '{n} položky', items.length)}>
    {#snippet actions()}
      {#if focus || month != null || query}
        <Button variant="ghost" size="sm" icon="x" onclick={() => ((focus = ''), (month = null), (query = ''))}>{t('Zrušit filtr')}</Button>
      {/if}
    {/snippet}
    <div class="filters">
      <input class="input" type="search" bind:value={query} placeholder={t('Hledat v poznámce')} aria-label={t('Hledat v poznámce')} />
      <select class="input" bind:value={focus} aria-label={t('Kategorie')}>
        <option value="">{t('Všechny kategorie')}</option>
        {#each cats as c (c.key)}<option value={c.key}>{c.label}</option>{/each}
      </select>
      <select class="input" bind:value={month} aria-label={t('Měsíc')}>
        <option value={null}>{t('Celý rok')}</option>
        {#each monthNames as m, i (i)}<option value={i}>{monthLong(i)}</option>{/each}
      </select>
    </div>
    {#if !groups.length}
      <p class="muted">{t('Žádný výdaj neodpovídá filtru.')}</p>
    {/if}
    {#each groups as g (g.m)}
      <h3 class="month"><span>{monthLong(g.m)}</span><span class="num">{cur(g.sum)}</span></h3>
      <ul class="list">
        {#each g.items as e (e.id)}
          <li class={{ current: e.id === editing }}>
            <i class="dot" style:background="var(--cat-{e.slot + 1})" aria-hidden="true"></i>
            <div class="main">
              <span class="what">{e.note && e.note !== 'zaplaceno' ? e.note : ts(e.label)}</span>
              <span class="meta muted">
                {dm(e.date)}{#if e.note && e.note !== 'zaplaceno'} · {ts(e.label)}{/if}
                {#if !e.editable}· {t('z tabulky trenérky')}{/if}
                {#if e.unpaid}<span class="unpaid-m">· {t('nezaplaceno')}</span>{/if}
              </span>
            </div>
            {#if e.unpaid}<span class="unpaid-d"><Badge tone="warn">{t('nezaplaceno')}</Badge></span>{/if}
            <b class="num amt">{money(e.amount, e.currency, 2)}</b>
            {#if e.editable && data.can_write}
              <span class="acts">
                <Button variant="ghost" size="sm" icon="pencil" label={t('Upravit')} onclick={() => edit(e)} />
                <Button variant="ghost" size="sm" icon="x" label={t('Smazat')} onclick={() => remove(e.id)} />
              </span>
            {/if}
          </li>
        {/each}
      </ul>
    {/each}
    {#if data.other_currency}<p class="muted small">{tn('{n} výdaj v jiné měně než {mena} není v součtech.', '{n} výdajů v jiné měně než {mena} není v součtech.', data.other_currency, { mena: data.currency })}</p>{/if}
    <p class="muted small">{t('Platby z tabulky trenérky se mění jen v tabulce; tady jde upravit a smazat jen ručně zapsané výdaje.')}</p>
    <p class="muted small">{t('Částky jsou v měně {mena}; změníš ji v nastavení modulu Náklady.', { mena: data.currency })} <a href="/app/moduly" onclick={link}>{t('Moduly')}</a></p>
  </Card>

  {#if data.year_totals.filter(([, v]) => v > 0).length > 1}
    <Card title={t('Po letech')}>
      <TrendChart label={t('Náklady po letech')} kind="bar" points={data.year_totals.map(([y, v]) => ({ x: String(y), y: v }))} fmt={(v) => num(v)} height={140} />
    </Card>
  {/if}

  {#if cats.length}
    <details class="card tbl">
      <summary>{t('Tabulka po kategoriích a měsících')}</summary>
      <div class="scroll">
        <table>
          <thead>
            <tr><th>{t('Kategorie')}</th>{#each monthNames as m (m)}<th class="num">{m}</th>{/each}<th class="num">{t('Celkem')}</th></tr>
          </thead>
          <tbody>
            {#each cats as c (c.key)}
              <tr>
                <td>{c.label}</td>
                {#each c.months as v, i (i)}<td class={['num', { zero: !v }]}>{v ? num(v) : '–'}</td>{/each}
                <td class="num"><b>{cur(c.total)}</b></td>
              </tr>
            {/each}
          </tbody>
          <tfoot>
            <tr><th>{t('Celkem')}</th>{#each data.months as v, i (i)}<th class="num">{v ? num(v) : '–'}</th>{/each}<th class="num">{cur(data.total)}</th></tr>
          </tfoot>
        </table>
      </div>
    </details>
  {/if}
{/if}

<style>
  .kpis,
  .two {
    margin-bottom: var(--sp-4);
  }
  .two {
    display: grid;
    align-items: start;
    grid-template-columns: minmax(0, 3fr) minmax(0, 2fr);
    gap: var(--sp-4);
  }
  .two > :global(.card) {
    margin: 0;
  }
  .add {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(150px, 1fr));
    gap: var(--sp-3);
    align-items: end;
  }
  .form-actions {
    display: flex;
    gap: var(--sp-2);
  }
  .legend {
    display: flex;
    flex-wrap: wrap;
    gap: 2px var(--sp-2);
    list-style: none;
    padding: 0;
    margin: var(--sp-2) 0 0;
  }
  .legend button,
  .bars button {
    border: 0;
    background: none;
    font: inherit;
    color: inherit;
    cursor: pointer;
    text-align: left;
  }
  .legend button {
    display: flex;
    align-items: center;
    gap: 6px;
    min-height: 32px;
    font-size: var(--fs-xs);
    color: var(--text-2);
  }
  .legend i {
    width: 10px;
    height: 10px;
    border-radius: 3px;
  }
  .off {
    opacity: 0.45;
  }
  .bars {
    list-style: none;
    padding: 0;
    margin: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .bars button {
    display: flex;
    flex-direction: column;
    gap: 6px;
    width: 100%;
    min-height: 44px;
    padding: 8px;
    border-radius: var(--radius-sm);
  }
  .bars button:hover,
  .bars button.on {
    background: var(--line-soft);
  }
  .bar-head {
    display: flex;
    justify-content: space-between;
    gap: var(--sp-2);
    font-size: var(--fs-sm);
  }
  .name {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .name i {
    width: 10px;
    height: 10px;
    border-radius: 3px;
  }
  .share {
    display: inline-block;
    min-width: 36px;
    text-align: right;
    font-size: var(--fs-xs);
  }
  .track {
    height: 8px;
    border-radius: var(--r-full);
    background: var(--line-soft);
    overflow: hidden;
  }
  .fill {
    display: block;
    height: 100%;
    border-radius: var(--r-full);
  }
  .filters {
    display: grid;
    grid-template-columns: minmax(0, 2fr) minmax(0, 1fr) minmax(0, 1fr);
    gap: var(--sp-2);
    margin-bottom: var(--sp-3);
  }
  .month {
    display: flex;
    justify-content: space-between;
    margin: var(--sp-4) 0 var(--sp-1);
    font-size: var(--fs-xs);
    font-weight: var(--fw-semibold);
    text-transform: uppercase;
    letter-spacing: 0.04em;
    color: var(--muted);
  }
  .list {
    list-style: none;
    padding: 0;
    margin: 0;
  }
  .list li {
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    min-height: 52px;
    padding: 6px 4px;
    border-top: 1px solid var(--line-soft);
  }
  .list li.current {
    background: var(--accent-soft);
  }
  .dot {
    width: 10px;
    height: 10px;
    border-radius: 50%;
    flex: none;
  }
  .main {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-width: 0;
  }
  .what {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .meta {
    font-size: var(--fs-xs);
  }
  .amt {
    white-space: nowrap;
  }
  .acts {
    display: flex;
  }
  .tbl summary {
    cursor: pointer;
    font-weight: var(--fw-semibold);
    padding: var(--sp-1) 0;
  }
  .scroll {
    overflow-x: auto;
    margin-top: var(--sp-3);
  }
  .zero {
    color: var(--muted);
  }
  .small {
    font-size: var(--fs-sm);
    margin: var(--sp-2) 0 0;
  }
  .unpaid-m {
    display: none;
    color: var(--warn);
  }
  @media (max-width: 720px) {
    .unpaid-d {
      display: none;
    }
    .unpaid-m {
      display: inline;
    }
    .two {
      grid-template-columns: 1fr;
    }
    .filters {
      grid-template-columns: 1fr 1fr;
    }
    .filters input {
      grid-column: 1 / -1;
    }
    .list li {
      gap: var(--sp-2);
    }
  }
</style>
