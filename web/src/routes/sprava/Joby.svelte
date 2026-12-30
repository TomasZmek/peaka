<script lang="ts">
  import { Notice, PageHeader, Skeleton } from '../../lib/ui';
  import { locale, t, ts } from '../../lib/i18n.svelte';
  import { get, post } from '../../lib/api';
  import SettingsTabs from '../../components/SettingsTabs.svelte';
  import { num } from '../../lib/format';

  type Job = { module: string; module_name: string; job: string; label: string; interval_min: number; last_start: string | null; running: boolean };
  type Run = { started_at: string; module: string; job: string; result: string; records: number | null; message: string };
  type Data = { jobs: Job[]; runs: Run[]; can_run: boolean };

  let data = $state<Data | null>(null);
  let error = $state('');
  let msg = $state('');
  let timer: ReturnType<typeof setTimeout> | undefined;

  async function load() {
    clearTimeout(timer);
    try {
      data = await get<Data>('/api/v1/joby');
      error = '';
      // dokud něco běží, obnovovat
      if (data.jobs.some((j) => j.running)) timer = setTimeout(load, 2500);
    } catch (e) {
      error = (e as Error).message;
    }
  }
  load();
  $effect(() => () => clearTimeout(timer));

  async function run(j: Job) {
    msg = '';
    try {
      await post(`/api/v1/joby/${j.module}/${j.job}`);
      j.running = true;
      timer = setTimeout(load, 800);
    } catch (e) {
      msg = (e as Error).message;
    }
  }

  const every = (m: number) => (m % 1440 === 0 ? `${m / 1440} d` : m % 60 === 0 ? `${m / 60} h` : `${m} min`);
  const ago = (at: string | null) => {
    if (!at) return '–';
    const d = new Date(at.replace(' ', 'T'));
    const min = Math.round((Date.now() - +d) / 60000);
    if (isNaN(min)) return at;
    if (min < 1) return t('právě teď');
    if (min < 60) return t('před {min} min', { min });
    if (min < 1440) return t('před {h} h', { h: Math.round(min / 60) });
    return d.toLocaleString(locale(), { day: 'numeric', month: 'numeric', hour: '2-digit', minute: '2-digit' });
  };
  const resultClass = (r: string) => (r === 'ok' ? 'ok' : r === 'chyba' ? 'bad' : 'muted');
  const resultLabel = (r: string) => (r === 'ok' ? t('v pořádku') : r);
</script>

<SettingsTabs />

<PageHeader title={t('Joby')} subtitle={t('Úlohy modulů, které běží samy v intervalu: stahování z Garminu, mapy, predikce. Tady je jde spustit hned.')} />

{#if error}
  <Notice tone="bad">{t('Joby nejdou načíst: {chyba}', { chyba: error })}</Notice>
{:else if !data}
  <div aria-busy="true"><Skeleton height="300px" /></div>
{:else}
  <section class="card">
    {#if !data.jobs.length}
      <p class="muted">{t('Žádný zapnutý modul nemá joby.')}</p>
    {:else}
      <ul class="jobs">
        {#each data.jobs as j (j.module + '/' + j.job)}
          <li>
            <div class="what">
              <b>{ts(j.label)}</b>
              <span class="muted small">{ts(j.module_name)} · {t('každých {interval}', { interval: every(j.interval_min) })}</span>
            </div>
            <span class="muted small last">{j.running ? '' : t('naposledy {kdy}', { kdy: ago(j.last_start) })}</span>
            {#if j.running}
              <span class="running" role="status"><i></i>{t('běží…')}</span>
            {:else if data.can_run}
              <button class="btn" onclick={() => run(j)}>{t('Spustit')}</button>
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
    {#if msg}<p class="msg-err" role="alert">{msg}</p>{/if}
  </section>

  <section class="card">
    <div class="runs-head">
      <h2>{t('Poslední běhy')}</h2>
      <button class="btn" onclick={load}>{t('Obnovit')}</button>
    </div>
    {#if !data.runs.length}
      <p class="muted">{t('Zatím žádné běhy.')}</p>
    {:else}
      <div class="scroll">
        <table>
          <thead><tr><th>{t('Start')}</th><th>{t('Job')}</th><th>{t('Výsledek')}</th><th class="num">{t('Záznamů')}</th><th>{t('Zpráva')}</th></tr></thead>
          <tbody>
            {#each data.runs as r, i (i)}
              <tr>
                <td class="nw">{ago(r.started_at)}</td>
                <td class="nw">{r.module}/{r.job}</td>
                <td class={['nw', resultClass(r.result)]}>{resultLabel(r.result)}</td>
                <td class="num">{r.records == null ? '–' : num(r.records)}</td>
                <td class="msg" title={r.message}>{ts(r.message)}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {/if}
  </section>
{/if}

<style>
  h2 {
    font-size: var(--fs-base);
    margin: 0;
  }
  section {
    margin-bottom: var(--gap);
  }
  .jobs {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .jobs li {
    display: flex;
    gap: 16px;
    align-items: center;
    padding: 12px 0;
  }
  .jobs li + li {
    border-top: 1px solid var(--line-soft);
  }
  .what {
    display: flex;
    flex-direction: column;
    gap: 2px;
    flex: 1;
    min-width: 0;
  }
  .last {
    white-space: nowrap;
  }
  .running {
    display: inline-flex;
    gap: 8px;
    align-items: center;
    font-size: var(--fs-md);
    color: var(--accent-strong);
    padding: 0 6px;
  }
  .running i {
    width: 10px;
    height: 10px;
    border-radius: 50%;
    background: var(--accent);
    animation: pulse 1s ease-in-out infinite;
  }
  @keyframes pulse {
    50% {
      opacity: 0.3;
    }
  }
  .runs-head {
    display: flex;
    justify-content: space-between;
    align-items: center;
    margin-bottom: 8px;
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
    padding: 7px 8px;
    text-align: left;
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
  .nw {
    white-space: nowrap;
  }
  .num {
    text-align: right;
    font-family: var(--font-num);
  }
  .msg {
    max-width: 420px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-2);
  }
  .small {
    font-size: var(--fs-sm);
  }
  .ok {
    color: var(--ok);
  }
  .bad,
  .err {
    color: var(--bad);
  }
  @media (max-width: 640px) {
    .jobs li {
      flex-wrap: wrap;
      gap: 6px 12px;
    }
    .what {
      flex-basis: 100%;
    }
  }
</style>
