<script lang="ts">
  import { Empty, Notice, PageHeader, Skeleton } from '../../lib/ui';
  import { locale, t, tc, tn, ts } from '../../lib/i18n.svelte';
  import { get } from '../../lib/api';
  import { link } from '../../lib/router.svelte';
  import { num, clock, dm } from '../../lib/format';
  import TrendChart from '../../components/TrendChart.svelte';

  type Upcoming = {
    id: string;
    name: string;
    date: string;
    days: number;
    countdown: string;
    distance_m: number | null;
    goal_s: number | null;
    goal_pace: number | null;
    coach_pace: string | null;
    note: string;
    weeks: [string, number][];
    runs: number;
    longest_km: number | null;
    longest_date: string | null;
    longest_name: string | null;
    plan_left: number;
  };
  type Past = { id: string; name: string; date: string; distance_m: number | null; goal_s: number | null; result_s: number | null; pace: number | null };
  type Data = { upcoming: Upcoming[]; past: Past[]; goals: string | null; weeks_window: number };

  const load = get<Data>('/m/race-prep/data');
  const dist = (m: number | null) => (m == null ? t('vzdálenost neuvedena') : num(m / 1000, Math.abs(m / 1000 - Math.round(m / 1000)) < 0.05 ? 0 : 1) + ' km');
  const longDate = (iso: string) => new Date(iso + 'T12:00:00').toLocaleDateString(locale(), { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric' });
  const diff = (p: Past) => (p.result_s != null && p.goal_s != null ? Math.round(p.result_s - p.goal_s) : null);
</script>

<PageHeader title={t('Příprava na závody')} subtitle={t('Odpočet, cílové tempo a jak vypadá objem posledních týdnů před závodem.')} />

{#await load}
  <div aria-busy="true"><Skeleton height="400px" /></div>
{:then d}
  {#if !d.upcoming.length}
    <div class="card">
      <Empty icon="flag" title={t('Žádný nadcházející závod.')}>
        {t('Závody přicházejí z tabulky trenérky (list Poznámky) nebo je zapíšeš na stránce')} <a href="/app/zavody" onclick={link}>{t('Závody')}</a>.
      </Empty>
    </div>
  {/if}

  {#each d.upcoming as r (r.id)}
    <section class="card race">
      <div class="top">
        <div class="count">
          <span class="days">{r.days}</span>
          <span class="muted">{tn('den', 'dny', r.days ?? 0)}</span>
        </div>
        <div class="title">
          <h2><a href={'/app/zavody/' + encodeURIComponent(r.id)} onclick={link}>{r.name}</a></h2>
          <p class="muted">{longDate(r.date)} · {dist(r.distance_m)} · {ts(r.countdown)}</p>
          {#if r.note}<p class="note">{ts(r.note)}</p>{/if}
        </div>
      </div>
      <div class="kpis">
        <div><span class="label">{t('Cílový čas')}</span><b>{r.goal_s == null ? '–' : clock(r.goal_s)}</b></div>
        <div><span class="label">{t('Cílové tempo')}</span><b>{r.goal_pace == null ? '–' : clock(r.goal_pace) + ' /km'}</b></div>
        <div><span class="label">{t('Tempo od trenérky')}</span><b>{r.coach_pace ? r.coach_pace + ' /km' : '–'}</b></div>
        <div>
          <span class="label">{tn('Nejdelší běh ({n} týden)', 'Nejdelší běh ({n} týdnů)', d.weeks_window)}</span>
          <b>{r.longest_km == null ? '–' : num(r.longest_km, 1) + ' km'}</b>
          {#if r.longest_km != null && r.distance_m}
            <span class="muted small">{t('{procent} % závodu', { procent: num((r.longest_km * 1000 * 100) / r.distance_m) })}{r.longest_date ? ' · ' + dm(r.longest_date) : ''}</span>
          {/if}
        </div>
        <div>
          <span class="label">{t('Zbývá v plánu')}</span>
          <b>{r.plan_left}</b>
          <a class="small" href="/app/kalendar" onclick={link}>{t('kalendář')}</a>
        </div>
      </div>
      <h3>{t('Kilometry po týdnech')}</h3>
      <TrendChart label={t('Kilometry po týdnech před závodem {nazev}', { nazev: r.name })} kind="bar" points={r.weeks.map(([x, y]) => ({ x, y }))} xfmt={dm} fmt={(v) => num(v)} />
      <p class="muted small">{tn('{n} běh', '{n} běhy', r.runs)} {tn('za poslední {n} týden.', 'za posledních {n} týdnů.', d.weeks_window)}</p>
    </section>
  {/each}

  {#if d.goals}
    <p class="muted goals"><span class="label">{t('Cíle z dotazníku')}</span> {d.goals}</p>
  {/if}

  {#if d.past.length}
    <section class="card">
      <h2>{t('Proběhlé závody')}</h2>
      <div class="scroll">
      <table>
        <thead>
          <tr><th>{t('Datum')}</th><th>{t('Závod')}</th><th class="num">{t('Vzdálenost')}</th><th class="num">{tc('cílový čas', 'Cíl')}</th><th class="num">{t('Výsledek')}</th><th class="num">{t('Tempo')}</th><th class="num">{t('Proti cíli')}</th></tr>
        </thead>
        <tbody>
          {#each d.past as p (p.id)}
            <tr>
              <td>{dm(p.date)} {p.date.slice(0, 4)}</td>
              <td><a href={'/app/zavody/' + encodeURIComponent(p.id)} onclick={link}>{p.name}</a></td>
              <td class="num">{p.distance_m == null ? '–' : dist(p.distance_m)}</td>
              <td class="num">{p.goal_s == null ? '–' : clock(p.goal_s)}</td>
              <td class="num"><b>{p.result_s == null ? '–' : clock(p.result_s)}</b></td>
              <td class="num">{p.pace == null ? '–' : clock(p.pace) + ' /km'}</td>
              <td class="num">
                {#if diff(p) != null}
                  <span class={diff(p)! <= 0 ? 'ok' : 'bad'}>{diff(p)! <= 0 ? '−' : '+'}{clock(Math.abs(diff(p)!))}</span>
                {:else}–{/if}
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
      </div>
      <p class="muted small">{t('Výsledek je běh ze dne závodu s nejbližší vzdáleností (±15 %).')}</p>
    </section>
  {/if}
{:catch e}
  <Notice tone="bad">{t('Data nejdou načíst: {chyba}', { chyba: e.message })}</Notice>
{/await}

<style>
  h2 {
    margin: 0;
    font-size: var(--fs-xl);
  }
  h3 {
    font-size: var(--fs-base);
    margin: 20px 0 8px;
  }
  .race {
    margin-bottom: var(--gap);
  }
  .top {
    display: flex;
    gap: 20px;
    align-items: center;
  }
  .count {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    min-width: 96px;
    height: 96px;
    border-radius: var(--r-xl);
    background: var(--accent-soft);
  }
  .days {
    font-family: var(--font-num);
    font-size: var(--fs-3xl);
    font-weight: var(--fw-semibold);
    line-height: 1;
    color: var(--accent-strong);
  }
  .title p {
    margin: 4px 0 0;
  }
  .note {
    font-size: var(--fs-md);
  }
  .kpis {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(160px, 1fr));
    gap: 16px;
    margin-top: 20px;
    padding-top: 16px;
    border-top: 1px solid var(--line-soft);
  }
  .kpis div {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .kpis b {
    font-family: var(--font-num);
    font-size: var(--fs-xl);
    font-weight: var(--fw-semibold);
  }
  .small {
    font-size: var(--fs-sm);
  }
  .race > .small {
    margin: 8px 0 0;
  }
  .goals {
    display: flex;
    gap: 10px;
    align-items: baseline;
    margin: 0 4px var(--gap);
  }
  .scroll {
    overflow-x: auto;
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: var(--fs-md);
    margin-top: 12px;
  }
  th,
  td {
    padding: 7px 8px;
    text-align: left;
    white-space: nowrap;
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
  .ok {
    color: var(--ok);
    font-weight: var(--fw-semibold);
  }
  .bad {
    color: var(--bad);
    font-weight: var(--fw-semibold);
  }
</style>
