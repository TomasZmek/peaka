<script lang="ts">
  import { locale, t, tn } from '../../lib/i18n.svelte';
  import { get } from '../../lib/api';
  import { link } from '../../lib/router.svelte';
  import { num } from '../../lib/format';

  type Report = {
    at: string;
    plan: number;
    plan_removed: number;
    profile_changed: number;
    races: number;
    blocks: number;
    expenses: number;
    removed: number;
    skipped_rows: number;
    ignored_sheets: string[];
  };
  const load = get<Report | null>('/m/sheet/data');

  const when = (at: string) => {
    const d = new Date(at.replace(' ', 'T'));
    if (isNaN(+d)) return at;
    const days = Math.floor((Date.now() - +d) / 86400000);
    const rel = days <= 0 ? t('dnes') : days === 1 ? t('včera') : tn('před {n} dnem', 'před {n} dny', days);
    return `${rel}, ${d.toLocaleString(locale(), { day: 'numeric', month: 'numeric', year: 'numeric', hour: '2-digit', minute: '2-digit' })}`;
  };
</script>

<h1>{t('Tabulka trenérky')}</h1>
<p class="muted lead">{t('Plán, tempa, závody a platby přicházejí z tabulky přes n8n. Tady je, co přineslo poslední načtení.')}</p>

{#await load}
  <div class="card sk" aria-busy="true"></div>
{:then r}
  {#if !r}
    <div class="card empty">
      <p>{t('Zatím žádný import.')}</p>
      <p class="muted">{t('Až n8n pošle tabulku, objeví se tu souhrn.')}</p>
    </div>
  {:else}
    <section class="card">
      <p class="when"><span class="label">{t('Poslední import')}</span> <b>{when(r.at)}</b></p>
      <div class="stats">
        <a class="stat" href="/app/kalendar" onclick={link}><b>{num(r.plan)}</b><span>{t('dní plánu')}</span></a>
        <div class="stat"><b>{num(r.profile_changed)}</b><span>{t('změn v profilu (tempa, PB, cíle)')}</span></div>
        <a class="stat" href="/app/m/race-prep" onclick={link}><b>{num(r.races)}</b><span>{t('závodů')}</span></a>
        <a class="stat" href="/app/kalendar" onclick={link}><b>{num(r.blocks)}</b><span>{t('blokací')}</span></a>
        <a class="stat" href="/app/m/costs" onclick={link}><b>{num(r.expenses)}</b><span>{t('měsíčních plateb')}</span></a>
        <div class={['stat', { warn: r.plan_removed + r.removed > 0 }]}><b>{num(r.plan_removed + r.removed)}</b><span>{t('smazáno (z tabulky zmizelo)')}</span></div>
        <div class={['stat', { warn: r.skipped_rows > 0 }]}><b>{num(r.skipped_rows)}</b><span>{t('nepřečtených řádků')}</span></div>
      </div>
      {#if r.ignored_sheets.length}
        <p class="muted small">{t('Neimportované listy: {listy}', { listy: r.ignored_sheets.join(', ') })}</p>
      {/if}
    </section>
  {/if}
  <p class="muted small hint">
    {t('Tabulku posílá n8n na')} <code>POST /m/sheet/import</code> {t('s API tokenem s oprávněním')} <code>sheet:write</code>
    {t('(stránka Tokeny). Úpravy plánu v aplikaci Peaka (stav, RPE, vazba na aktivitu) další import nepřepíše.')}
  </p>
{:catch e}
  <div class="card err">{t('Data nejdou načíst: {chyba}', { chyba: e.message })}</div>
{/await}

<style>
  h1 {
    margin: 0 0 4px;
  }
  .lead {
    margin: 0 0 20px;
  }
  .when {
    margin: 0 0 16px;
    display: flex;
    gap: 10px;
    align-items: baseline;
    flex-wrap: wrap;
  }
  .stats {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(150px, 1fr));
    gap: 12px;
  }
  .stat {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 14px 16px;
    border-radius: var(--radius-sm);
    background: var(--bg);
    color: inherit;
    text-decoration: none;
  }
  a.stat:hover {
    background: var(--accent-soft);
  }
  .stat b {
    font-family: var(--font-num);
    font-size: 1.5rem;
    font-weight: 600;
  }
  .stat span {
    font-size: 0.8125rem;
    color: var(--text-2);
  }
  .stat.warn b {
    color: var(--warn);
  }
  .small {
    font-size: 0.8125rem;
  }
  .hint {
    margin: 16px 4px 0;
  }
  .empty {
    text-align: center;
    padding: 32px;
  }
  .empty p {
    margin: 4px 0;
  }
  .err {
    color: var(--bad);
  }
  .sk {
    height: 240px;
  }
</style>
