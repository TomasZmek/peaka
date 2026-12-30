<script lang="ts">
  import { Empty, Notice, PageHeader, Segmented, Skeleton } from '../../lib/ui';
  import { locale, t, tn, ts } from '../../lib/i18n.svelte';
  import { get, post, put, del } from '../../lib/api';
  import { route, navigate, link } from '../../lib/router.svelte';
  import { num, dm, money } from '../../lib/format';
  import TrendChart from '../../components/TrendChart.svelte';

  type Row = { key: string; label: string; months: number[]; total: number };
  type Own = { id: string; date: string; category: string; label: string; amount: number; currency: string; note: string };
  type Data = {
    year: number;
    years: number[];
    currency: string;
    total: number;
    prev_total: number;
    unpaid: number;
    other_currency: number;
    months: number[];
    categories: Row[];
    own: Own[];
    manual_categories: [string, string][];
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
      .then((d) => ((data = d), (error = '')))
      .catch((e) => (error = e.message));
  });

  // částky v měně sportovce (nastavení modulu, #225)
  const czk = (v: number) => money(v, data?.currency ?? 'CZK');
  // zkratky měsíců podle jazyka
  const monthNames = $derived(Array.from({ length: 12 }, (_, i) => new Date(2026, i, 15).toLocaleDateString(locale(), { month: 'short' }).replace('.', '')));
  const today = new Date().toISOString().slice(0, 10);
  let f = $state({ date: today, category: 'vybaveni', amount: '', note: '' });
  let formError = $state('');
  // id upravovaného výdaje (#254); prázdné = nový zápis
  let editing = $state('');
  let form = $state<HTMLFormElement>();
  async function save(e: SubmitEvent) {
    e.preventDefault();
    formError = '';
    try {
      if (editing) await put('/m/costs/data/' + encodeURIComponent(editing), f);
      else await post('/m/costs/data', f);
      f = { date: today, category: f.category, amount: '', note: '' };
      editing = '';
      reload++;
    } catch (err) {
      formError = (err as Error).message;
    }
  }
  function edit(e: Own) {
    editing = e.id;
    formError = '';
    f = { date: e.date, category: e.category, amount: String(e.amount), note: e.note };
    form?.scrollIntoView({ behavior: 'smooth', block: 'center' });
    form?.querySelector<HTMLInputElement>('input[inputmode="decimal"]')?.focus({ preventScroll: true });
  }
  function cancel() {
    editing = '';
    formError = '';
    f = { date: today, category: f.category, amount: '', note: '' };
  }
  async function remove(id: string) {
    if (!confirm(t('Smazat výdaj?'))) return;
    try {
      await del('/m/costs/data/' + encodeURIComponent(id));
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
  {/snippet}
</PageHeader>

{#if error}
  <Notice tone="bad">{t('Náklady nejdou načíst: {chyba}', { chyba: error })}</Notice>
{:else if !data}
  <div aria-busy="true"><Skeleton height="400px" /></div>
{:else}
  <section class="kpis">
    <div class="card kpi"><span class="label">{t('Celkem za rok')}</span><b>{czk(data.total)}</b></div>
    <div class="card kpi"><span class="label">{t('Loni')}</span><b>{data.prev_total ? czk(data.prev_total) : '–'}</b></div>
    <div class="card kpi"><span class="label">{t('Průměr za měsíc')}</span><b>{czk(data.total / Math.max(1, data.months.filter((m) => m > 0).length))}</b></div>
    <div class={['card', 'kpi', { warn: data.unpaid > 0 }]}><span class="label">{t('Nezaplaceno podle tabulky')}</span><b>{czk(data.unpaid)}</b></div>
  </section>

  {#if data.categories.length}
    <section class="card">
      <h2>{t('Po měsících')}</h2>
      <TrendChart label={t('Náklady po měsících {rok}', { rok: data.year })} kind="bar" points={data.months.map((y, i) => ({ x: monthNames[i], y }))} fmt={(v) => num(v)} />
    </section>
    <section class="card tbl">
      <h2>{t('Po kategoriích')}</h2>
      <div class="scroll">
        <table>
          <thead>
            <tr><th>{t('Kategorie')}</th>{#each monthNames as m (m)}<th class="num">{m}</th>{/each}<th class="num">{t('Celkem')}</th></tr>
          </thead>
          <tbody>
            {#each data.categories as c (c.key)}
              <tr>
                <td>{ts(c.label)}</td>
                {#each c.months as v, i (i)}<td class={['num', { zero: !v }]}>{v ? num(v) : '–'}</td>{/each}
                <td class="num"><b>{czk(c.total)}</b></td>
              </tr>
            {/each}
          </tbody>
          <tfoot>
            <tr><th>{t('Celkem')}</th>{#each data.months as v, i (i)}<th class="num">{v ? num(v) : '–'}</th>{/each}<th class="num">{czk(data.total)}</th></tr>
          </tfoot>
        </table>
      </div>
      {#if data.other_currency}<p class="muted small">{tn('{n} výdaj v jiné měně než {mena} není v součtech.', '{n} výdajů v jiné měně než {mena} není v součtech.', data.other_currency, { mena: data.currency })}</p>{/if}
    </section>
  {:else}
    <div class="card"><Empty compact icon="wallet" title={t('Za tento rok žádné výdaje. Platby přicházejí z tabulky trenérky (modul Tabulka), další jde zapsat níž.')} /></div>
  {/if}

  <section class="card">
    <h2>{t('Ručně zapsané výdaje')}</h2>
    {#if data.can_write}
      <form class={['add', { editing }]} onsubmit={save} bind:this={form}>
        <label>{t('Datum')}<input type="date" bind:value={f.date} required /></label>
        <label>{t('Kategorie')}
          <select bind:value={f.category}>{#each data.manual_categories as [k, l] (k)}<option value={k}>{ts(l)}</option>{/each}</select>
        </label>
        <label>{t('Částka ({mena})', { mena: data.currency })}<input inputmode="decimal" bind:value={f.amount} required placeholder="0" /></label>
        <label class="grow">{t('Poznámka')}<input bind:value={f.note} maxlength="200" placeholder={t('např. boty')} /></label>
        <button class="btn btn-primary">{editing ? t('Uložit změny') : t('Zapsat')}</button>
        {#if editing}<button type="button" class="btn" onclick={cancel}>{t('Zrušit')}</button>{/if}
      </form>
      {#if formError}<p class="msg-err" role="alert">{formError}</p>{/if}
    {/if}
    {#if data.own.length}
      <ul class="own">
        {#each data.own as e (e.id)}
          <li class={{ current: e.id === editing }}>
            <span class="muted">{dm(e.date)}</span>
            <span class="pill">{ts(e.label)}</span>
            <span class="note">{e.note}</span>
            <b>{money(e.amount, e.currency, 2)}</b>
            {#if data.can_write}
              <span class="acts">
                <button class="link" onclick={() => edit(e)}>{t('Upravit')}</button>
                <button class="link" onclick={() => remove(e.id)}>{t('Smazat')}</button>
              </span>
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
    <p class="muted small">{t('Platby z tabulky trenérky se mění jen v tabulce; tady jde upravit a smazat jen ručně zapsané výdaje.')}</p>
    <p class="muted small">{t('Částky jsou v měně {mena}; změníš ji v nastavení modulu Náklady.', { mena: data.currency })} <a href="/app/moduly" onclick={link}>{t('Moduly')}</a></p>
  </section>
{/if}

<style>
  h2 {
    font-size: var(--fs-base);
    margin: 0 0 12px;
  }
  .kpis {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(180px, 1fr));
    gap: var(--gap);
    margin-bottom: var(--gap);
  }
  .kpi {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .kpi b {
    font-family: var(--font-num);
    font-size: var(--fs-2xl);
    font-weight: var(--fw-semibold);
  }
  .kpi.warn b {
    color: var(--warn);
  }
  section.card {
    margin-bottom: var(--gap);
  }
  .scroll {
    overflow-x: auto;
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: var(--fs-sm);
  }
  th,
  td {
    padding: 7px 6px;
    text-align: left;
    white-space: nowrap;
  }
  thead th {
    font-weight: var(--fw-medium);
    color: var(--muted);
    font-size: var(--fs-2xs);
    text-transform: uppercase;
    letter-spacing: 0.04em;
    border-bottom: 1px solid var(--line);
  }
  tbody tr + tr td {
    border-top: 1px solid var(--line-soft);
  }
  tfoot th {
    border-top: 1px solid var(--line);
  }
  .num {
    text-align: right;
    font-family: var(--font-num);
    font-variant-numeric: tabular-nums;
  }
  .zero {
    color: var(--muted);
  }
  .add {
    display: flex;
    gap: 10px;
    align-items: flex-end;
    flex-wrap: wrap;
    margin-bottom: 12px;
  }
  .add label {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: var(--fs-sm);
    color: var(--text-2);
  }
  .add .grow {
    flex: 1;
    min-width: 160px;
  }
  .add input,
  .add select {
    font: inherit;
    font-size: var(--fs-base);
    padding: 9px 10px;
    border: 1px solid var(--line);
    border-radius: var(--radius-sm);
    background: var(--surface);
    color: var(--text);
  }
  .add input[inputmode='decimal'] {
    width: 110px;
  }
  .own {
    list-style: none;
    padding: 0;
    margin: 0 0 8px;
  }
  .own li {
    display: flex;
    gap: 12px;
    align-items: center;
    padding: 8px 0;
    border-top: 1px solid var(--line-soft);
  }
  .own .note {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .own b {
    font-family: var(--font-num);
  }
  .pill {
    font-size: var(--fs-xs);
    padding: 2px 10px;
    border-radius: var(--r-full);
    background: var(--line-soft);
  }
  .own li.current {
    background: var(--accent-soft);
  }
  .add.editing {
    padding: 10px;
    border-radius: var(--radius-sm);
    background: var(--accent-soft);
  }
  .acts {
    display: flex;
    gap: 4px;
  }
  .link {
    border: 0;
    background: none;
    color: var(--accent);
    cursor: pointer;
    font: inherit;
    font-size: var(--fs-sm);
    /* dotykový cíl aspoň 44 px na výšku */
    min-height: 44px;
    padding: 0 8px;
  }
  .link:last-child {
    color: var(--bad);
  }
  .small {
    font-size: var(--fs-sm);
    margin: 8px 0 0;
  }
</style>
