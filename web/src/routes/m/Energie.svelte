<script lang="ts">
  // Energie (#343): denní výdej podle Garminu a podle Peaky (#342) a předpověď na týden podle plánu.
  import { Card, Empty, Notice, PageHeader, Segmented, Skeleton, Stat } from '../../lib/ui';
  import { t, tn } from '../../lib/i18n.svelte';
  import { get } from '../../lib/api';
  import { num, dm, dayShort } from '../../lib/format';
  import TrendChart from '../../components/TrendChart.svelte';

  type Day = {
    date: string;
    garmin_total: number | null;
    garmin_active: number | null;
    worn_h: number | null;
    full_day: boolean;
    bmr: number | null;
    bmr_method: 'katch' | 'mifflin' | 'garmin' | null;
    neat: number | null;
    exercise: number;
    tef: number | null;
    total: number | null;
    run: number;
    workouts: number;
    neat_estimated: boolean;
  };
  type PlanKcal = { text: string; kind: string; kcal: number; basis: 'km' | 'typical' | 'minutes' | 'typical_min'; km: number | null; min: number | null };
  type Forecast = { date: string; bmr: number | null; neat: number | null; exercise: number; total: number | null; plans: PlanKcal[] };
  type Data = {
    days: Day[];
    averages: { full_days: number; garmin_total: number | null; total: number | null; bmr: number | null; neat: number | null; exercise: number | null; diff_pct: number | null };
    forecast: Forecast[];
    baseline: { neat_weekday: number | null; neat_weekend: number | null; days: number; run_km: number | null };
    forecast_avg: number | null;
    correction_pct: number;
    weight_kg: number | null;
  };

  let days = $state(28);
  let data = $state<Data | null>(null);
  let error = $state('');
  function load() {
    get<Data>(`/m/energy/data?days=${days}`)
      .then((d) => ((data = d), (error = '')))
      .catch((e) => (error = String(e)));
  }
  load();

  const method = (m: Day['bmr_method']) =>
    m === 'katch' ? t('z hmotnosti bez tuku (Katch-McArdle)') : m === 'mifflin' ? t('z váhy, výšky a věku (Mifflin-St Jeor)') : m === 'garmin' ? t('podle Garminu') : '';
  const basis = (p: PlanKcal) =>
    p.basis === 'km'
      ? t('{km} km podle plánu', { km: num(p.km, 1) })
      : p.basis === 'typical'
        ? t('typický běh {km} km', { km: num(p.km, 1) })
        : p.basis === 'minutes'
          ? t('{min} min podle plánu', { min: num(p.min) })
          : t('obvykle {min} min', { min: num(p.min) });
  const last = (d: Data) => [...d.days].reverse().find((x) => x.bmr_method)?.bmr_method ?? null;
  const peak = (d: Data) => Math.max(1, ...d.forecast.map((f) => f.total ?? 0));
  const diffNote = (d: Data) =>
    d.averages.garmin_total == null
      ? ''
      : t('Garmin {kcal} kcal · {rozdil} %', { kcal: num(d.averages.garmin_total), rozdil: `${(d.averages.diff_pct ?? 0) > 0 ? '+' : ''}${num(d.averages.diff_pct, 1)}` });
</script>

<PageHeader title={t('Energie')} subtitle={t('Kolik denně spálíš: vlastní odhad Peaky vedle čísel z Garminu a výhled na příští týden podle plánu.')}>
  {#snippet actions()}
    <Segmented
      label={t('Období')}
      value={days}
      onchange={(v) => ((days = v), load())}
      options={[
        { value: 14, label: t('14 dní') },
        { value: 28, label: t('28 dní') },
        { value: 90, label: t('90 dní') },
      ]}
    />
  {/snippet}
</PageHeader>

{#if error}
  <Notice tone="bad">{t('Data o výdeji se nepodařilo načíst: {chyba}', { chyba: error })}</Notice>
{:else if !data}
  <div aria-busy="true"><Skeleton height="420px" /></div>
{:else if !data.days.some((d) => d.total != null || d.garmin_total != null)}
  <Empty icon="flame" title={t('Zatím žádná data o výdeji')}>
    {t('Výdej se počítá z denního souhrnu Garminu (kalorie a doba nošení hodinek). Objeví se po další synchronizaci.')}
  </Empty>
{:else}
    <section class="stats">
    <Stat size="lg" label={t('Průměrný výdej podle Peaky')} value={num(data.averages.total)} unit={t('kcal/den')} note={diffNote(data)} highlight />
    <Stat label={t('Příštích 7 dní')} value={num(data.forecast_avg)} unit={t('kcal/den')} note={t('podle plánu a běžného dne')} />
    <Stat label={t('Bazální metabolismus')} value={num(data.averages.bmr)} unit="kcal" note={method(last(data))} />
  </section>

  {#if data.averages.full_days === 0}
    <Notice tone="warn">{t('V období není žádný den s hodinkami aspoň 20 hodin. Průměry a předpověď potřebují dny, kdy hodinky nosíš celý den včetně spánku.')}</Notice>
  {:else if data.averages.full_days < 7}
    <Notice tone="info">{tn('Průměr je jen z {n} dne s hodinkami celý den, bude přesnější s dalšími dny.', 'Průměr je jen z {n} dní s hodinkami celý den, bude přesnější s dalšími dny.', data.averages.full_days)}</Notice>
  {/if}

  <div class="grid">
    <Card title={t('Příštích 7 dní')} sub={t('Bazální + běžný pohyb + plánované tréninky')}>
      <ul class="fc">
        {#each data.forecast as f (f.date)}
          <li>
            <span class="day">{dayShort(f.date)}</span>
            <span class="what">
              {#if f.plans.length}
                {#each f.plans as p, i (i)}
                  <span class="plan">{p.text}<small class="muted">{basis(p)} · {num(p.kcal)} kcal</small></span>
                {/each}
              {:else}
                <span class="muted">{t('bez tréninku')}</span>
              {/if}
              <span class="bar" aria-hidden="true">
                <span class="base" style:width="{(((f.bmr ?? 0) + (f.neat ?? 0)) / peak(data)) * 100}%"></span>
                <span class="ex" style:width="{(f.exercise / peak(data)) * 100}%"></span>
              </span>
            </span>
            <span class="kcal">{f.total == null ? '–' : num(f.total)}</span>
          </li>
        {/each}
      </ul>
      <p class="muted small legend">
        <span class="sw base"></span>{t('bez tréninku')}
        <span class="sw ex"></span>{t('trénink')}
      </p>
    </Card>

    <Card title={t('Z čeho se výdej skládá')} sub={t('Průměr dní s hodinkami celý den')}>
      <div class="parts">
        <Stat plain size="sm" label={t('Bazální')} value={num(data.averages.bmr)} unit="kcal" />
        <Stat plain size="sm" label={t('Pohyb mimo trénink')} value={num(data.averages.neat)} unit="kcal" />
        <Stat plain size="sm" label={t('Trénink')} value={num(data.averages.exercise)} unit="kcal" />
        <Stat plain size="sm" label={t('Trávení jídla')} value={num(data.averages.total == null ? null : data.averages.total / 11)} unit="kcal" />
      </div>
      <p class="muted small">
        {t('Běžný den mimo trénink: všední {vsedni} kcal, víkend {vikend} kcal pohybu.', { vsedni: num(data.baseline.neat_weekday), vikend: num(data.baseline.neat_weekend) })}
      </p>
    </Card>
  </div>

  <div class="stack">
  <Card title={t('Výdej po dnech')} sub={t('Odhad Peaky v kcal')}>
    <TrendChart label={t('Denní výdej podle Peaky')} kind="bar" points={data.days.map((x) => ({ x: x.date, y: x.total }))} xfmt={dm} color="var(--c-energy)" />
  </Card>

  <Card title={t('Garmin a Peaka po dnech')} flush>
    <div class="scroll">
      <table>
        <thead>
          <tr>
            <th>{t('Den')}</th>
            <th class="r">Garmin</th>
            <th class="r">Peaka</th>
            <th class="r">{t('Trénink')}</th>
            <th class="r">{t('Nošení')}</th>
          </tr>
        </thead>
        <tbody>
          {#each [...data.days].reverse() as x (x.date)}
            <tr class={{ partial: !x.full_day }}>
              <td>{dayShort(x.date)}</td>
              <td class="r num">{num(x.garmin_total)}</td>
              <td class="r num"><b>{x.neat_estimated && x.total != null ? '≈ ' : ''}{num(x.total)}</b></td>
              <td class="r num">{x.workouts ? num(x.exercise) : '–'}</td>
              <td class="r num">{x.worn_h == null ? '–' : `${num(x.worn_h, 1)} h`}</td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  </Card>
  </div>

  <p class="muted small foot">
    {t('Jak Peaka počítá: běh podle váhy a vzdálenosti (asi 1 kcal na kg a km) a stoupání, ostatní tréninky a pohyb z Garminu srážené o {srazka} % (hodinky je spíš nadhodnocují), bazální metabolismus ze složení těla nebo z profilu, k tomu 10 % na trávení jídla. Šedé řádky jsou dny s hodinkami méně než 20 hodin, do průměrů se nepočítají; ≈ = den bez souhrnu z Garminu, pohyb mimo trénink je z běžného dne.', { srazka: num(data.correction_pct) })}
  </p>
{/if}

<style>
  .stats {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: var(--gap);
    margin-bottom: var(--gap);
  }
  @media (max-width: 640px) {
    .stats {
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }
    .stats > :global(:first-child) {
      grid-column: 1 / -1;
    }
  }
  .grid {
    display: grid;
    grid-template-columns: minmax(0, 1.4fr) minmax(0, 1fr);
    gap: var(--gap);
    margin: var(--gap) 0;
  }
  @media (max-width: 800px) {
    .grid {
      grid-template-columns: minmax(0, 1fr);
    }
  }
  .fc {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .fc li {
    display: grid;
    grid-template-columns: 56px minmax(0, 1fr) auto;
    gap: 10px;
    align-items: start;
    padding: 10px 0;
    border-bottom: 1px solid var(--line);
  }
  .fc li:last-child {
    border-bottom: 0;
  }
  .day {
    font-weight: var(--fw-semibold);
  }
  .what {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
  }
  .plan {
    display: flex;
    flex-direction: column;
    overflow-wrap: anywhere;
  }
  .kcal {
    font-family: var(--font-num);
    font-weight: var(--fw-semibold);
  }
  .bar {
    display: flex;
    gap: 2px;
    height: 8px;
    margin-top: 2px;
  }
  .bar span,
  .sw {
    border-radius: 4px;
  }
  .base {
    background: color-mix(in srgb, var(--c-energy) 35%, transparent);
  }
  .ex {
    background: var(--c-energy);
  }
  .legend {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 8px 0 0;
  }
  .sw {
    display: inline-block;
    width: 12px;
    height: 8px;
    margin-left: 8px;
  }
  .sw:first-child {
    margin-left: 0;
  }
  .parts {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 12px;
    margin-bottom: 10px;
  }
  .scroll {
    overflow-x: auto;
  }
  .r {
    text-align: right;
  }
  tr.partial td {
    color: var(--muted);
  }
  .foot {
    margin-top: var(--gap);
  }
  /* ZavodDetail má globální .card + .card { margin-top }, v mřížce a sloupci tady mezery dělá gap */
  .stats > :global(.card),
  .grid > :global(.card),
  .stack > :global(.card) {
    margin: 0;
  }
  .stack {
    display: flex;
    flex-direction: column;
    gap: var(--gap);
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: var(--fs-md);
  }
  th,
  td {
    padding: 8px 12px;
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
    font-family: var(--font-num);
  }
  .small {
    font-size: var(--fs-sm);
  }
</style>
