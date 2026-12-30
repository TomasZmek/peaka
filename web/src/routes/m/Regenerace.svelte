<script lang="ts">
  import { Button, Card, Notice, PageHeader, Skeleton } from '../../lib/ui';
  import { t, ts } from '../../lib/i18n.svelte';
  import { get, type Me } from '../../lib/api';
  import CheckIn from '../../components/CheckIn.svelte';
  import GarminLoad, { type Garmin, type Stages } from '../../components/GarminLoad.svelte';
  import AiInsight, { type Insight } from '../../components/AiInsight.svelte';

  let { me }: { me: Me } = $props();
  import { num, change, dm } from '../../lib/format';
  import TrendChart from '../../components/TrendChart.svelte';
  import { link } from '../../lib/router.svelte';

  type Metric = { key: string; label: string; unit: string; week: number | null; base: number | null; higher_better: boolean };
  type Day = { date: string; load: number; acwr: number | null; hrv: number | null; rhr: number | null; body_battery: number | null; sleep_h: number | null; wellness: number | null; srpe: number | null;
    stress: number | null; steps: number | null; intensity_min: number | null; resp: number | null; spo2: number | null };
  type Data = {
    acwr: number | null;
    acwr_label: string | null;
    tone: 'ok' | 'warn' | 'bad' | 'muted';
    acute: number;
    chronic: number;
    advice: string | null;
    plan_today: string[];
    plan_tomorrow: string[];
    metrics: Metric[];
    days: Day[];
    rest_hr: number;
    max_hr: number;
    max_hr_source: string;
    sleep_stages: Stages | null;
    garmin: Garmin | null;
  };

  const load = get<Data>('/m/readiness/data');
  // poslední AI rozbor (#249), když je modul zapnutý a rozbor čerstvý; jinak nic
  let ai = $state<Insight | null>(null);
  get<{ latest: Insight | null }>('/m/ai-analysis/data')
    .then((d) => (ai = d.latest && Date.now() - new Date(d.latest.date).getTime() < 14 * 86400e3 ? d.latest : null))
    .catch(() => (ai = null));
  const series = (d: Data, k: keyof Day) => d.days.map((x) => ({ x: x.date, y: x[k] as number | null }));
  const dec = (m: Metric) => (m.key === 'sleep' ? 1 : 0);
  // u HRV a spánku je dobře víc, u klidového tepu míň; ±5 % je běžný šum
  function pct(m: Metric) {
    const c = change(m.week, m.base) ?? 0;
    return `${c > 0 ? '+' : ''}${num(c)} %`;
  }
  function tone(m: Metric) {
    const c = change(m.week, m.base);
    if (c == null) return '';
    const good = m.higher_better ? c >= -5 : c <= 5;
    return good ? 'ok' : 'bad';
  }
</script>

<PageHeader title={t('Zátěž a regenerace')} subtitle={t('Jestli tělo stíhá trénink: poměr zátěže posledního týdne a měsíce a regenerace podle HRV, klidového tepu a spánku.')} />

{#await load}
  <div aria-busy="true"><Skeleton height="400px" /></div>
{:then d}
  <section class="hero">
    <div class={['card', 'acwr', d.tone]}>
      <span class="label">{t('Poměr zátěže 7 / 28 dní')}</span>
      <span class="big">{d.acwr == null ? '–' : num(d.acwr, 2)}</span>
      <span class="state">{d.acwr_label ? ts(d.acwr_label) : t('Na poměr je zatím málo tréninků za posledních 28 dní.')}</span>
      <span class="muted small">{t('akutní {akutni} · chronická {chronicka} TRIMP/den', { akutni: num(d.acute), chronicka: num(d.chronic) })}</span>
    </div>
    <div class="card side">
      {#if d.advice}<p class="advice">{ts(d.advice)}</p>{:else}<p class="okmsg">{t('Regenerace drží krok se zátěží.')}</p>{/if}
      {#each [[t('Dnes v plánu'), d.plan_today], [t('Zítra v plánu'), d.plan_tomorrow]] as [l, p] (l)}
        <div class="plan">
          <span class="label">{l}</span>
          <span>{(p as string[]).length ? (p as string[]).join(' · ') : t('nic')}</span>
        </div>
      {/each}
    </div>
  </section>

  <div class="checkin"><CheckIn canEdit={me.can.wellness} /></div>

  {#if ai}
    <div class="ai">
      <Card title={t('AI rozbor')} sub={dm(ai.date)}>
        {#snippet actions()}<Button size="sm" variant="ghost" href="/app/m/ai-analysis">{t('Celý rozbor')}</Button>{/snippet}
        <AiInsight insight={ai} compact />
      </Card>
    </div>
  {/if}

  <section class="metrics">
    {#each d.metrics as m (m.key)}
      <div class="card metric">
        <span class="label">{ts(m.label)}</span>
        <span class="v">{num(m.week, dec(m))}<small>{ts(m.unit)}</small></span>
        <span class="muted small">
          {t('průměr 7 dní · základ 28 dní {hodnota}', { hodnota: num(m.base, dec(m)) })}
          {#if change(m.week, m.base) != null}<b class={tone(m)}>{pct(m)}</b>{/if}
        </span>
      </div>
    {/each}
  </section>

  {#if d.garmin || d.sleep_stages}<GarminLoad garmin={d.garmin} stages={d.sleep_stages} />{/if}

  <section class="charts">
    <div class="card"><h2>{t('Zátěž po dnech')}</h2><TrendChart label={t('Denní zátěž TRIMP')} kind="bar" points={series(d, 'load')} xfmt={dm} /></div>
    <div class="card">
      <h2>{t('Poměr zátěže')}</h2>
      <TrendChart label={t('Poměr akutní a chronické zátěže')} points={series(d, 'acwr')} fmt={(v) => num(v, 2)} xfmt={dm} band={[0.8, 1.3]} color="var(--c-load)" />
      <p class="muted small">{t('Zelené pásmo 0,8–1,3 je obvyklé, nad 1,5 roste zátěž příliš rychle.')}</p>
    </div>
    <div class="card"><h2>HRV</h2><TrendChart label={t('HRV v ms')} points={series(d, 'hrv')} xfmt={dm} color="var(--c-hrv)" /></div>
    <div class="card"><h2>{t('Klidový tep')}</h2><TrendChart label={t('Klidový tep')} points={series(d, 'rhr')} xfmt={dm} color="var(--c-hr)" /></div>
    <div class="card"><h2>{t('Spánek')}</h2><TrendChart label={t('Spánek v hodinách')} points={series(d, 'sleep_h')} fmt={(v) => num(v, 1)} xfmt={dm} color="var(--c-sleep)" /></div>
    {#if d.days.some((x) => x.wellness != null)}
      <div class="card"><h2>{t('Subjektivní stav')}</h2><TrendChart label={t('Skóre ranního check-inu 0–100')} points={series(d, 'wellness')} xfmt={dm} color="var(--accent)" /></div>
    {/if}
    {#if d.days.some((x) => x.srpe != null)}
      <div class="card">
        <h2>{t('Zátěž podle pocitu')}</h2>
        <TrendChart label={t('Session RPE: RPE × minuty')} kind="bar" points={series(d, 'srpe')} xfmt={dm} color="var(--c-load)" />
        <p class="muted small">{t('RPE zapsané u aktivity nebo u plánu krát délka v minutách; doplňuje TRIMP z tepu.')}</p>
      </div>
    {/if}
    {#if d.days.some((x) => x.stress != null)}
      <div class="card"><h2>{t('Stres přes den')}</h2><TrendChart label={t('Průměrný stres podle Garminu (0–100)')} points={series(d, 'stress')} xfmt={dm} color="var(--c-hr)" /></div>
    {/if}
    {#if d.days.some((x) => x.steps != null)}
      <div class="card"><h2>{t('Kroky')}</h2><TrendChart label={t('Kroky za den')} kind="bar" points={series(d, 'steps')} xfmt={dm} color="var(--c-energy)" /></div>
    {/if}
    {#if d.days.some((x) => x.resp != null)}
      <div class="card"><h2>{t('Dech v noci')}</h2><TrendChart label={t('Průměrná dechová frekvence v noci (dechů/min)')} points={series(d, 'resp')} fmt={(v) => num(v, 1)} xfmt={dm} color="var(--c-sleep)" /></div>
    {/if}
    {#if d.days.some((x) => x.spo2 != null)}
      <div class="card"><h2>{t('SpO2 v noci')}</h2><TrendChart label={t('Průměrné SpO2 v noci (%)')} points={series(d, 'spo2')} fmt={(v) => num(v, 1)} xfmt={dm} color="var(--c-hrv)" /></div>
    {/if}
    <div class="card"><h2>{t('Body battery ráno')}</h2><TrendChart label={t('Body battery')} points={series(d, 'body_battery')} xfmt={dm} color="var(--c-energy)" /></div>
  </section>

  <p class="muted small foot">
    {t('Zátěž je TRIMP z průměrného tepu (klidový {klidovy}, maximální {maximalni} – {zdroj}, každá aktivita s maximem platným v její den;', { klidovy: num(d.rest_hr), maximalni: num(d.max_hr), zdroj: ts(d.max_hr_source) })}
    <a href="/app/zony" onclick={link}>{t('Zóny')}</a>). {t('Aktivita bez tepu se počítá jako lehká.')}
    {t('Je to orientační ukazatel, ne lékařská rada.')}
  </p>
{:catch e}
  <Notice tone="bad">{t('Data nejdou načíst: {chyba}', { chyba: e.message })}</Notice>
{/await}

<style>
  .ai {
    margin-bottom: var(--gap);
  }
  .checkin {
    margin-bottom: var(--gap);
  }
  h2 {
    font-size: var(--fs-base);
    margin: 0 0 10px;
  }
  .hero {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1.4fr);
    gap: var(--gap);
    margin-bottom: var(--gap);
  }
  .acwr {
    display: flex;
    flex-direction: column;
    gap: 6px;
    border-left: 4px solid var(--muted);
  }
  .acwr.ok {
    border-left-color: var(--ok);
  }
  .acwr.warn {
    border-left-color: var(--warn);
  }
  .acwr.bad {
    border-left-color: var(--bad);
  }
  .big {
    font-family: var(--font-num);
    font-size: var(--fs-3xl);
    font-weight: var(--fw-semibold);
    line-height: 1;
  }
  .state {
    font-weight: var(--fw-semibold);
  }
  .ok .state,
  b.ok {
    color: var(--ok);
  }
  .warn .state {
    color: var(--warn);
  }
  .bad .state,
  b.bad {
    color: var(--bad);
  }
  .side {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .advice,
  .okmsg {
    margin: 0;
    padding: 10px 14px;
    border-radius: var(--radius-sm);
    font-weight: var(--fw-semibold);
  }
  .advice {
    background: color-mix(in srgb, var(--warn) 14%, transparent);
  }
  .okmsg {
    background: color-mix(in srgb, var(--ok) 12%, transparent);
  }
  .plan {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .metrics {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(200px, 1fr));
    gap: var(--gap);
    margin-bottom: var(--gap);
  }
  .metric {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .v {
    font-family: var(--font-num);
    font-size: var(--fs-2xl);
    font-weight: var(--fw-semibold);
  }
  .v small {
    font-family: var(--font);
    font-size: var(--fs-sm);
    font-weight: 400;
    color: var(--muted);
    margin-left: 4px;
  }
  .charts {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(380px, 100%), 1fr));
    gap: var(--gap);
  }
  .small {
    font-size: var(--fs-sm);
  }
  .charts .small {
    margin: 8px 0 0;
  }
  .foot {
    margin-top: 20px;
  }
  .err {
    color: var(--bad);
  }
  @media (max-width: 860px) {
    .hero {
      grid-template-columns: 1fr;
    }
    .charts {
      grid-template-columns: 1fr;
    }
  }
</style>
