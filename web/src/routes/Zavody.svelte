<script lang="ts">
  import { locale, t, tc, tn, ts } from '../lib/i18n.svelte';
  import { get, post, del, type NavItem } from '../lib/api';
  import PageLinks from '../components/PageLinks.svelte';
  import { link } from '../lib/router.svelte';
  import { num, clock, dm } from '../lib/format';

  type Race = { id: string; date: string; name: string; distance_m: number | null; goal_s: number | null; note: string; source: string; manual: boolean; days: number | null };
  type Data = { upcoming: Race[]; past: Race[]; can_write: boolean };

  let data = $state<Data | null>(null);
  let error = $state('');
  async function load() {
    try {
      data = await get<Data>('/api/v1/zavody');
      error = '';
    } catch (e) {
      error = (e as Error).message;
    }
  }
  load();

  const dist = (m: number | null) => (m == null ? '–' : num(m / 1000, Math.abs(m / 1000 - Math.round(m / 1000)) < 0.05 ? 0 : 1) + ' km');
  const pace = (r: Race) => (r.goal_s && r.distance_m ? clock(r.goal_s / (r.distance_m / 1000)) + ' /km' : '');
  const longDate = (iso: string) => new Date(iso + 'T12:00:00').toLocaleDateString(locale(), { weekday: 'short', day: 'numeric', month: 'long', year: 'numeric' });
  const src = (s: string) => (s === 'sheet' ? t('z tabulky') : s === 'manual' ? t('ručně') : s === 'garmin-bridge' ? t('z Garminu') : s);

  const empty = { date: '', name: '', distance_km: '', goal_time: '', note: '' };
  let f = $state({ ...empty });
  let formError = $state('');
  let saving = $state(false);
  async function add(e: SubmitEvent) {
    e.preventDefault();
    formError = '';
    saving = true;
    try {
      await post('/api/v1/zavody', f);
      f = { ...empty };
      await load();
    } catch (err) {
      formError = (err as Error).message;
    } finally {
      saving = false;
    }
  }
  async function remove(r: Race) {
    if (!confirm(t('Smazat závod {nazev}?', { nazev: r.name }))) return;
    try {
      await del('/api/v1/zavody/' + encodeURIComponent(r.id));
      await load();
    } catch (err) {
      formError = (err as Error).message;
    }
  }
</script>

<header class="head">
  <div>
    <h1>{t('Závody')}</h1>
    <p class="muted">{t('Nadcházející a proběhlé závody. Berou se z kalendáře Garmin Connect, další jde zapsat tady. Jeden den = jeden závod.')}</p>
  </div>
  <div class="tools"><PageLinks parent="/app/zavody" /></div>
</header>

{#if error}
  <div class="card err">{t('Závody nejdou načíst: {chyba}', { chyba: error })}</div>
{:else if !data}
  <div class="card sk" aria-busy="true"></div>
{:else}
  <section>
    <h2>{t('Nadcházející')}</h2>
    {#if data.upcoming.length}
      <ul class="races">
        {#each data.upcoming as r (r.id)}
          <li class="card race">
            <div class="count">
              <b>{r.days}</b>
              <span>{tn('den', 'dny', r.days ?? 0)}</span>
            </div>
            <div class="info">
              <h3>{r.name}</h3>
              <p class="muted">{longDate(r.date)} · {dist(r.distance_m)}</p>
              {#if r.note}<p class="note">{ts(r.note)}</p>{/if}
            </div>
            <div class="goal">
              {#if r.goal_s}
                <span class="label">{tc('cílový čas', 'Cíl')}</span>
                <b>{clock(r.goal_s)}</b>
                <span class="muted">{pace(r)}</span>
              {/if}
            </div>
            <div class="act">
              <span class="pill">{src(r.source)}</span>
              {#if data.can_write && r.manual}<button class="link" onclick={() => remove(r)}>{t('Smazat')}</button>{/if}
            </div>
          </li>
        {/each}
      </ul>
    {:else}
      <div class="card empty muted">{t('Žádný nadcházející závod.')}</div>
    {/if}
  </section>

  {#if data.can_write}
    <section class="card">
      <h2>{t('Zapsat závod')}</h2>
      <form class="add" onsubmit={add}>
        <label>{t('Datum')}<input type="date" bind:value={f.date} required /></label>
        <label class="grow">{t('Název')}<input bind:value={f.name} required maxlength="120" placeholder={t('např. Jarní desítka')} /></label>
        <label>{t('Vzdálenost (km)')}<input class="short" inputmode="decimal" bind:value={f.distance_km} placeholder="10" /></label>
        <label>{t('Cílový čas')}<input class="short" bind:value={f.goal_time} placeholder={t('h:mm:ss')} /></label>
        <label class="full">{t('Poznámka')}<input bind:value={f.note} maxlength="2000" /></label>
        <button class="btn btn-primary" disabled={saving}>{t('Zapsat')}</button>
      </form>
      {#if formError}<p class="err" role="alert">{formError}</p>{/if}
      <p class="muted small">{t('Závody z Garminu (a z tabulky) se mění jen tam. Na den, kde už závod je, Peaka druhý nepřidá.')}</p>
    </section>
  {/if}

  {#if data.past.length}
    <section class="card">
      <h2>{t('Proběhlé')}</h2>
      <div class="scroll">
        <table>
          <thead><tr><th>{t('Datum')}</th><th>{t('Závod')}</th><th class="num">{t('Vzdálenost')}</th><th class="num">{tc('cílový čas', 'Cíl')}</th><th>{t('Poznámka')}</th><th></th></tr></thead>
          <tbody>
            {#each data.past as r (r.id)}
              <tr>
                <td>{dm(r.date)} {r.date.slice(0, 4)}</td>
                <td><b>{r.name}</b></td>
                <td class="num">{dist(r.distance_m)}</td>
                <td class="num">{r.goal_s ? clock(r.goal_s) : '–'}</td>
                <td class="muted">{ts(r.note)}</td>
                <td>{#if data.can_write && r.manual}<button class="link" onclick={() => remove(r)}>{t('Smazat')}</button>{/if}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    </section>
  {/if}
{/if}

<style>
  .head {
    display: flex;
    justify-content: space-between;
    align-items: end;
    gap: 16px;
    flex-wrap: wrap;
    margin-bottom: 20px;
  }
  h1 {
    margin: 0 0 4px;
  }
  .head p {
    margin: 0;
  }
  h2 {
    font-size: 0.9375rem;
    margin: 0 0 12px;
  }
  section {
    margin-bottom: var(--gap);
  }
  .races {
    list-style: none;
    padding: 0;
    margin: 0;
    display: grid;
    gap: 12px;
  }
  .race {
    display: grid;
    grid-template-columns: 72px minmax(0, 1fr) auto auto;
    gap: 20px;
    align-items: center;
  }
  .count {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    height: 72px;
    border-radius: 16px;
    background: var(--accent-soft);
  }
  .count b {
    font-family: var(--font-num);
    font-size: 1.75rem;
    font-weight: 600;
    line-height: 1;
    color: var(--accent-strong);
  }
  .count span {
    font-size: 0.75rem;
    color: var(--text-2);
  }
  h3 {
    margin: 0;
    font-size: 1.0625rem;
  }
  .info p {
    margin: 2px 0 0;
    font-size: 0.875rem;
  }
  .goal {
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    gap: 1px;
  }
  .goal b {
    font-family: var(--font-num);
    font-size: 1.25rem;
    font-weight: 600;
  }
  .goal .muted {
    font-size: 0.8125rem;
  }
  .act {
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    gap: 6px;
  }
  .pill {
    font-size: 0.75rem;
    padding: 2px 10px;
    border-radius: 999px;
    background: var(--line-soft);
    white-space: nowrap;
  }
  .link {
    border: 0;
    background: none;
    color: var(--bad);
    cursor: pointer;
    font: inherit;
    font-size: 0.8125rem;
    padding: 0;
  }
  .add {
    display: flex;
    gap: 10px;
    align-items: flex-end;
    flex-wrap: wrap;
  }
  .add label {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 0.8125rem;
    color: var(--text-2);
  }
  .add .grow {
    flex: 1;
    min-width: 200px;
  }
  .add .full {
    flex: 1 1 100%;
  }
  .add input {
    font: inherit;
    font-size: 0.9375rem;
    padding: 9px 10px;
    border: 1px solid var(--line);
    border-radius: var(--radius-sm);
    background: var(--surface);
    color: var(--text);
  }
  .add .short {
    width: 110px;
  }
  .scroll {
    overflow-x: auto;
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: 0.875rem;
  }
  th,
  td {
    padding: 8px;
    text-align: left;
    white-space: nowrap;
  }
  thead th {
    font-weight: 500;
    color: var(--muted);
    font-size: 0.75rem;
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
  }
  .small {
    font-size: 0.8125rem;
    margin: 10px 0 0;
  }
  .empty {
    padding: 24px;
    text-align: center;
  }
  .err {
    color: var(--bad);
  }
  .sk {
    height: 300px;
  }
  @media (max-width: 640px) {
    .race {
      grid-template-columns: 60px minmax(0, 1fr);
      gap: 12px 14px;
    }
    .count {
      height: 60px;
    }
    .goal,
    .act {
      grid-column: 2;
      flex-direction: row;
      align-items: baseline;
      gap: 8px;
    }
  }
</style>
