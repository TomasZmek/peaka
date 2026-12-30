<script lang="ts">
  import { Notice, PageHeader, Skeleton } from '../../lib/ui';
  import { t, ts } from '../../lib/i18n.svelte';
  import { get } from '../../lib/api';
  import { num, clock, dm, monthShort } from '../../lib/format';
  import TrendChart from '../../components/TrendChart.svelte';
  import { link } from '../../lib/router.svelte';

  type Prediction = { label: string; now_s: number | null; then_s: number | null; pb: string | null; coach_pace: string | null; history: [string, number][] };
  type Month = { month: string; km: number; long_runs: number; longest_km: number; aerobic_pace: number | null };
  type Data = {
    predictions: Prediction[];
    vo2max: number | null;
    vo2max_3m: number | null;
    vo2_history: [string, number][];
    aerobic_band: { lo: number; hi: number; source: string };
    band_changed: boolean;
    long_km: number;
    months: Month[];
    scores: { date: string; endurance: number | null; hill: number | null }[];
    lt_history: [string, number | null, number | null][];
  };

  const load = get<Data>('/m/progress/data');
  let pick = $state(2); // půlmaraton
  const last = <T,>(a: T[]) => a[a.length - 1];
  const delta = (p: Prediction) => (p.now_s != null && p.then_s != null ? p.now_s - p.then_s : null);
</script>

<PageHeader title={t('Vývoj výkonnosti')} subtitle={t('Jak se zlepšuješ: predikce závodních časů, VO2max, skóre vytrvalosti a kopců, laktátový práh, tempo při stejném tepu a objem po měsících.')} />

{#await load}
  <div aria-busy="true"><Skeleton height="400px" /></div>
{:then d}
  <section class="preds">
    {#each d.predictions as p, i (p.label)}
      <button class={['card', 'pred', { on: pick === i }]} onclick={() => (pick = i)} aria-pressed={pick === i}>
        <span class="label">{ts(p.label)}</span>
        <span class="v">{p.now_s == null ? '–' : clock(p.now_s)}</span>
        {#if delta(p) != null}
          <span class={['chg', delta(p)! <= 0 ? 'ok' : 'bad']}>
            {t('{zmena} za 3 měsíce', { zmena: (delta(p)! <= 0 ? '−' : '+') + clock(Math.abs(delta(p)!)) })}
          </span>
        {:else}
          <span class="chg muted">{t('predikce Garminu')}</span>
        {/if}
        <span class="meta muted">
          {#if p.pb}PB {p.pb}{/if}{#if p.pb && p.coach_pace} · {/if}{#if p.coach_pace}{t('tempo od trenérky {tempo} /km', { tempo: p.coach_pace })}{/if}
        </span>
      </button>
    {/each}
  </section>

  <section class="grid2">
    <div class="card">
      <h2>{t('Predikce: {zavod}', { zavod: ts(d.predictions[pick].label) })}</h2>
      {#if d.predictions[pick].history.length >= 2}
        <TrendChart label={t('Vývoj predikce')} points={d.predictions[pick].history.map(([x, y]) => ({ x, y }))} fmt={clock} xfmt={dm} invert />
        <p class="muted small">{t('Níž = rychlejší.')}</p>
      {:else}
        <p class="muted">{t('Historie predikce se teprve sbírá (job „predikce“ v modulu Garmin, jednou za 6 hodin).')}</p>
      {/if}
    </div>
    <div class="card">
      <h2>VO2max</h2>
      <div class="vo2">
        <span class="v">{num(d.vo2max)}</span>
        {#if d.vo2max != null && d.vo2max_3m != null}
          <span class={['chg', d.vo2max >= d.vo2max_3m ? 'ok' : 'bad']}>
            {t('{zmena} za 3 měsíce', { zmena: (d.vo2max >= d.vo2max_3m ? '+' : '−') + num(Math.abs(d.vo2max - d.vo2max_3m)) })}
          </span>
        {/if}
      </div>
      <TrendChart label={t('VO2max z běhů')} points={d.vo2_history.map(([x, y]) => ({ x, y }))} fmt={(v) => num(v, 1)} xfmt={dm} color="var(--c-vo2)" />
    </div>
  </section>

  {#if d.scores.length || d.lt_history.length}
    <section class="grid3">
      {#if d.scores.some((s) => s.endurance != null)}
        <div class="card">
          <h2>{t('Endurance score')}</h2>
          <span class="v">{num(last(d.scores.filter((s) => s.endurance != null)).endurance)}</span>
          <TrendChart label={t('Vytrvalost podle Garminu, po týdnech')} points={d.scores.map((s) => ({ x: s.date, y: s.endurance }))} xfmt={dm} color="var(--c-vo2)" />
        </div>
      {/if}
      {#if d.scores.some((s) => s.hill != null)}
        <div class="card">
          <h2>{t('Hill score')}</h2>
          <span class="v">{num(last(d.scores.filter((s) => s.hill != null)).hill)}</span>
          <TrendChart label={t('Síla a vytrvalost do kopce podle Garminu, po týdnech')} points={d.scores.map((s) => ({ x: s.date, y: s.hill }))} xfmt={dm} color="var(--c-elev)" />
        </div>
      {/if}
      {#if d.lt_history.length}
        <div class="card">
          <h2>{t('Laktátový práh')}</h2>
          <div class="vo2">
            {#if last(d.lt_history)[2] != null}<span class="v">{clock(last(d.lt_history)[2]!)}<small class="muted"> /km</small></span>{/if}
            {#if last(d.lt_history)[1] != null}<span class="chg muted">{t('{tep} tepů/min', { tep: num(last(d.lt_history)[1]) })}</span>{/if}
          </div>
          {#if d.lt_history.filter((x) => x[2] != null).length >= 2}
            <TrendChart label={t('Tempo na laktátovém prahu')} points={d.lt_history.map(([x, , y]) => ({ x, y }))} fmt={clock} xfmt={dm} invert color="var(--c-pace)" />
          {:else}
            <p class="muted small">{t('Historie se sbírá z profilu sportovce: každá změna prahu v Garminu přidá bod.')}</p>
          {/if}
        </div>
      {/if}
    </section>
  {/if}

  <section class="grid2">
    <div class="card">
      <h2>{t('Tempo při stejném tepu')}</h2>
      <TrendChart label={t('Tempo v aerobním pásmu')} points={d.months.map((m) => ({ x: m.month, y: m.aerobic_pace }))} fmt={clock} xfmt={monthShort} invert color="var(--c-pace)" />
      <p class="muted small">
        {t('Průměrné tempo běhů s průměrným tepem {od}–{do} ({zdroj}).', { od: num(d.aerobic_band.lo), do: num(d.aerobic_band.hi - 1), zdroj: ts(d.aerobic_band.source) })}
        {#if d.band_changed}{t('Každý běh se počítá podle zón platných v jeho den.')}{/if}
        {t('Rychlejší tempo při stejném tepu = lepší aerobní kondice.')} <a href="/app/zony" onclick={link}>{t('Zóny')}</a>
      </p>
    </div>
    <div class="card">
      <h2>{t('Kilometry po měsících')}</h2>
      <TrendChart label={t('Kilometry po měsících')} kind="bar" points={d.months.map((m) => ({ x: m.month, y: m.km }))} xfmt={monthShort} />
    </div>
  </section>

  <section class="card">
    <h2>{t('Objem a dlouhé běhy')}</h2>
    <table>
      <thead><tr><th>{t('Měsíc')}</th><th class="num">km</th><th class="num">{t('běhy od {km} km', { km: num(d.long_km) })}</th><th class="num">{t('nejdelší')}</th><th class="num">{t('aerobní tempo')}</th></tr></thead>
      <tbody>
        {#each [...d.months].reverse() as m (m.month)}
          <tr>
            <td>{monthShort(m.month)}</td>
            <td class="num">{num(m.km)}</td>
            <td class="num">{m.long_runs || '–'}</td>
            <td class="num">{m.longest_km > 0 ? num(m.longest_km, 1) + ' km' : '–'}</td>
            <td class="num">{m.aerobic_pace == null ? '–' : clock(m.aerobic_pace) + ' /km'}</td>
          </tr>
        {/each}
      </tbody>
    </table>
  </section>
{:catch e}
  <Notice tone="bad">{t('Data nejdou načíst: {chyba}', { chyba: e.message })}</Notice>
{/await}

<style>
  h2 {
    font-size: var(--fs-base);
    margin: 0 0 10px;
  }
  .preds {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(150px, 1fr));
    gap: var(--gap);
    margin-bottom: var(--gap);
  }
  .pred {
    display: flex;
    flex-direction: column;
    gap: 4px;
    text-align: left;
    font: inherit;
    color: inherit;
    cursor: pointer;
  }
  .pred.on {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  .v {
    font-family: var(--font-num);
    font-size: var(--fs-2xl);
    font-weight: var(--fw-semibold);
    font-variant-numeric: tabular-nums;
  }
  .chg {
    font-size: var(--fs-sm);
    font-weight: var(--fw-semibold);
  }
  .chg.ok {
    color: var(--ok);
  }
  .chg.bad {
    color: var(--bad);
  }
  .meta {
    font-size: var(--fs-xs);
  }
  .grid2 {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(380px, 100%), 1fr));
    gap: var(--gap);
    margin-bottom: var(--gap);
  }
  .grid3 {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(300px, 100%), 1fr));
    gap: var(--gap);
    margin-bottom: var(--gap);
  }
  .vo2 {
    display: flex;
    align-items: baseline;
    gap: 12px;
    margin-bottom: 8px;
  }
  .small {
    font-size: var(--fs-sm);
    margin: 8px 0 0;
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: var(--fs-md);
  }
  th,
  td {
    padding: 7px 8px;
    text-align: left;
  }
  thead th {
    font-weight: var(--fw-medium);
    color: var(--muted);
    font-size: var(--fs-xs);
    text-transform: uppercase;
    letter-spacing: 0.04em;
    border-bottom: 1px solid var(--line);
  }
  tbody tr + tr td {
    border-top: 1px solid var(--line-soft);
  }
  .num {
    text-align: right;
    font-family: var(--font-num);
    font-variant-numeric: tabular-nums;
  }
  @media (max-width: 860px) {
    .grid2 {
      grid-template-columns: 1fr;
    }
  }
</style>
