<script lang="ts">
  import { Empty, Notice, PageHeader, Skeleton } from '../../lib/ui';
  import WeightCard from '../../components/WeightCard.svelte';
  import { t, tn, ts } from '../../lib/i18n.svelte';
  import { get, post, del, upload } from '../../lib/api';
  import { num, dm } from '../../lib/format';
  import TrendChart from '../../components/TrendChart.svelte';

  type Metric = { key: string; label: string; unit: string };
  type M = { id: string; source: string; date: string; values: Record<string, number>; note: string };
  type Data = { metrics: Metric[]; measurements: M[]; can_write: boolean; ocr: boolean };
  type Imported = { date: string | null; values: Record<string, number>; warnings: string[] };

  let data = $state<Data | null>(null);
  let error = $state('');
  let reload = $state(0);
  $effect(() => {
    void reload;
    get<Data>('/m/body/data')
      .then((d) => ((data = d), (error = '')))
      .catch((e) => (error = e.message));
  });

  // hlavní ukazatele: dlaždice a graf vývoje
  const MAIN = ['weight_kg', 'body_fat_pct', 'muscle_mass_kg', 'visceral_level'];
  // u těchto je pokles dobrý (barva změny)
  const LOWER_BETTER = new Set(['weight_kg', 'body_fat_pct', 'fat_mass_kg', 'visceral_level', 'visceral_area_cm2', 'waist_cm', 'whr', 'body_age', 'bmi']);
  const digits = (k: string) => (k === 'whr' ? 2 : ['bmr_kcal', 'tee_kcal', 'visceral_level', 'visceral_area_cm2', 'body_age', 'impedance'].includes(k) ? 0 : 1);
  const fmt = (k: string, v: number | undefined) => (v == null ? '–' : num(v, digits(k)));
  const meta = $derived(new Map((data?.metrics ?? []).map((m) => [m.key, m])));
  const latest = $derived(data?.measurements[0]);
  const prev = $derived(data?.measurements[1]);
  const kpis = $derived(
    MAIN.map((k) => {
      const v = latest?.values[k];
      const p = prev?.values[k];
      const diff = v != null && p != null ? v - p : null;
      const tone = !diff ? '' : diff < 0 === LOWER_BETTER.has(k) ? 'good' : 'bad';
      return { k, v, diff, tone };
    }),
  );
  let chartKey = $state('weight_kg');
  const series = $derived(
    (data?.measurements ?? [])
      .filter((m) => m.values[chartKey] != null)
      .slice()
      .reverse()
      .map((m) => ({ x: m.date, y: m.values[chartKey] })),
  );
  // sloupce tabulky: jen ukazatele, které má aspoň jedno měření
  const cols = $derived((data?.metrics ?? []).filter((m) => data?.measurements.some((x) => x.values[m.key] != null)));

  const today = new Date().toISOString().slice(0, 10);
  const empty = () => ({ date: today, note: '', v: {} as Record<string, string> });
  let f = $state(empty());
  let formError = $state('');
  let msg = $state('');
  let warnings = $state<string[]>([]);
  let busy = $state(false);
  let fileInput = $state<HTMLInputElement>();

  async function importImage(e: Event) {
    const file = (e.target as HTMLInputElement).files?.[0];
    if (!file) return;
    formError = msg = '';
    warnings = [];
    busy = true;
    try {
      const r = await upload<Imported>('/m/body/import', file);
      f = {
        date: r.date ?? f.date,
        note: t('import z obrázku protokolu'),
        v: Object.fromEntries(Object.entries(r.values).map(([k, v]) => [k, String(v).replace('.', ',')])),
      };
      warnings = r.warnings;
      msg = tn('Přečtena {n} hodnota. Zkontroluj ji proti protokolu a ulož.', 'Přečteno {n} hodnot. Zkontroluj je proti protokolu a ulož.', Object.keys(r.values).length);
    } catch (err) {
      formError = (err as Error).message;
    } finally {
      busy = false;
      if (fileInput) fileInput.value = '';
    }
  }

  async function save(e: SubmitEvent) {
    e.preventDefault();
    formError = msg = '';
    try {
      await post('/m/body/data', { date: f.date, note: f.note, ...f.v });
      f = empty();
      warnings = [];
      msg = t('Měření uloženo.');
      reload++;
    } catch (err) {
      formError = (err as Error).message;
    }
  }
  async function remove(m: M) {
    if (!confirm(t('Smazat měření z {datum}?', { datum: dm(m.date) }))) return;
    try {
      await del('/m/body/data/' + encodeURIComponent(m.id));
      reload++;
    } catch (err) {
      formError = (err as Error).message;
    }
  }
</script>

<PageHeader title={t('Složení těla')} subtitle={t('Měření z bioimpedanční váhy (např. ioi 353) a jejich vývoj. Zapiš ručně, nebo načti obrázek protokolu.')} />

<div class="weight"><WeightCard /></div>

{#if error}
  <Notice tone="bad">{t('Měření nejdou načíst: {chyba}', { chyba: error })}</Notice>
{:else if !data}
  <div aria-busy="true"><Skeleton height="240px" /></div>
{:else}
  {#if latest}
    <section class="kpis">
      {#each kpis as { k, v, diff, tone } (k)}
        <div class="card kpi">
          <span class="label">{ts(meta.get(k)?.label)}</span>
          <b>{fmt(k, v)} <small>{meta.get(k)?.unit}</small></b>
          {#if diff != null && prev}
            <span class={['delta', tone]}>{diff > 0 ? '+' : ''}{num(diff, digits(k))} od {dm(prev.date)}</span>
          {:else if latest}
            <span class="muted small">{dm(latest.date)}</span>
          {/if}
        </div>
      {/each}
    </section>

    <section class="card">
      <div class="row">
        <h2>{t('Vývoj')}</h2>
        <select class="input" bind:value={chartKey} aria-label={t('Ukazatel')}>
          {#each cols as m (m.key)}<option value={m.key}>{ts(m.label)}</option>{/each}
        </select>
      </div>
      {#if series.length > 1}
        <TrendChart label={t('Vývoj: {ukazatel}', { ukazatel: ts(meta.get(chartKey)?.label) })} points={series} xfmt={dm} fmt={(v) => num(v, digits(chartKey))} />
      {:else}
        <p class="muted">{t('Na graf jsou potřeba aspoň dvě měření s touto hodnotou.')}</p>
      {/if}
    </section>
  {:else}
    <div class="card"><Empty compact icon="scale" title={t('Zatím žádné měření.')} /></div>
  {/if}

  {#if data.can_write}
    <section class="card">
      <div class="row">
        <h2>{t('Nové měření')}</h2>
        {#if data.ocr}
          <label class="btn">
            {busy ? t('Čtu obrázek…') : t('Načíst z obrázku protokolu')}
            <input bind:this={fileInput} type="file" accept="image/jpeg,image/png" onchange={importImage} disabled={busy} hidden />
          </label>
        {/if}
      </div>
      <p class="muted small">
        {#if data.ocr}{t('Obrázek protokolu ioi 353 (sken nebo export stránky, JPEG/PNG) vyplní formulář přes OCR; fotku ořízni na stránku. Před uložením hodnoty zkontroluj.')}{:else}{t('OCR (Tesseract) tu není nainstalované, hodnoty zapiš ručně.')}{/if}
      </p>
      {#if msg}<p class="notice msg-ok">{msg}</p>{/if}
      {#if warnings.length}
        <ul class="notice warnings">{#each warnings as w (w)}<li>{ts(w)}</li>{/each}</ul>
      {/if}
      <form onsubmit={save}>
        <div class="grid">
          <label class="f">{t('Datum')}<input class="input" type="date" bind:value={f.date} required /></label>
          {#each data.metrics as m (m.key)}
            <label class="f">{ts(m.label)}{m.unit ? ` (${ts(m.unit)})` : ''}<input class="input" inputmode="decimal" bind:value={f.v[m.key]} /></label>
          {/each}
        </div>
        <div class="row end">
          <label class="f grow">{t('Poznámka')}<input class="input" bind:value={f.note} maxlength="300" /></label>
          <button class="btn btn-primary">{t('Uložit měření')}</button>
        </div>
      </form>
      {#if formError}<p class="notice msg-err" role="alert">{formError}</p>{/if}
    </section>
  {/if}

  {#if data.measurements.length}
    <section class="card">
      <h2>{t('Měření')}</h2>
      <div class="scroll-x">
        <table class="tbl">
          <thead>
            <tr>
              <th>{t('Datum')}</th>
              {#each cols as m (m.key)}<th class="num" title={ts(m.label)}>{ts(m.label)}{m.unit ? ` (${ts(m.unit)})` : ''}</th>{/each}
              <th></th>
            </tr>
          </thead>
          <tbody>
            {#each data.measurements as x (x.id)}
              <tr>
                <td title={x.note}>{dm(x.date)} {x.date.slice(0, 4)}</td>
                {#each cols as m (m.key)}<td class="num">{fmt(m.key, x.values[m.key])}</td>{/each}
                <td>{#if data.can_write && x.source === 'body'}<button class="link" onclick={() => remove(x)}>{t('Smazat')}</button>{/if}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    </section>
  {/if}
{/if}

<style>
  .weight {
    margin-bottom: var(--gap);
  }
  h2 {
    font-size: var(--fs-base);
    margin: 0;
  }
  section.card {
    margin-bottom: var(--gap);
  }
  .row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 12px;
    flex-wrap: wrap;
    margin-bottom: 12px;
  }
  .row.end {
    align-items: end;
    margin: 12px 0 0;
  }
  .row select {
    width: auto;
  }
  .grow {
    flex: 1;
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
  .kpi small {
    font-size: var(--fs-md);
    font-weight: 400;
    color: var(--text-2);
  }
  .delta {
    font-size: var(--fs-sm);
    color: var(--text-2);
  }
  .delta.good {
    color: var(--ok);
  }
  .delta.bad {
    color: var(--warn);
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(190px, 1fr));
    gap: 10px 12px;
  }
  .warnings {
    margin: 0 0 12px;
    padding-left: 28px;
  }
  label.btn {
    cursor: pointer;
  }
  td {
    white-space: nowrap;
  }
</style>
