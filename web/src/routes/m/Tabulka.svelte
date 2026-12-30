<script lang="ts">
  import { Badge, Button, Card, Empty, Notice, PageHeader, Skeleton } from '../../lib/ui';
  import { locale, t, tn, ts } from '../../lib/i18n.svelte';
  import { get, post } from '../../lib/api';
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
    via?: string;
  };
  // přímé čtení přes Google Sheets API (#250)
  type Direct = { key_set: boolean; client_email: string | null; key_error: string | null; spreadsheet_set: boolean; can_run: boolean };

  let load = $state(get<Report | null>('/m/sheet/data'));
  let direct = $state<Direct | null>(null);
  get<Direct>('/m/sheet/prime').then((d) => (direct = d)).catch(() => (direct = null));
  let busy = $state(false);
  let msg = $state('');
  let copied = $state(false);

  async function runNow() {
    busy = true;
    msg = '';
    try {
      const r = await post<Report | null>('/m/sheet/nacist');
      load = Promise.resolve(r);
    } catch (e) {
      msg = ts((e as Error).message);
    }
    busy = false;
  }

  async function copy(text: string) {
    await navigator.clipboard?.writeText(text);
    copied = true;
    setTimeout(() => (copied = false), 1500);
  }

  const when = (at: string) => {
    const d = new Date(at.replace(' ', 'T'));
    if (isNaN(+d)) return at;
    const days = Math.floor((Date.now() - +d) / 86400000);
    const rel = days <= 0 ? t('dnes') : days === 1 ? t('včera') : tn('před {n} dnem', 'před {n} dny', days);
    return `${rel}, ${d.toLocaleString(locale(), { day: 'numeric', month: 'numeric', year: 'numeric', hour: '2-digit', minute: '2-digit' })}`;
  };
</script>

<PageHeader title={t('Tabulka trenérky')} subtitle={t('Plán, tempa, závody a platby z Google tabulky trenérky. Tady je, co přineslo poslední načtení.')}>
  {#snippet actions()}
    {#if direct?.can_run}<Button variant="primary" icon="refresh-cw" {busy} onclick={runNow}>{t('Načíst teď')}</Button>{/if}
  {/snippet}
</PageHeader>
{#if msg}<Notice tone="bad">{msg}</Notice>{/if}

{#await load}
  <div aria-busy="true"><Skeleton height="240px" /></div>
{:then r}
  {#if !r}
    <div class="card"><Empty icon="sheet" title={t('Zatím žádný import.')}>{t('Až se tabulka načte (přímo z Google nebo přes n8n), objeví se tu souhrn.')}</Empty></div>
  {:else}
    <section class="card">
      <p class="when">
        <span class="label">{t('Poslední import')}</span> <b>{when(r.at)}</b>
        {#if r.via === 'google'}<Badge tone="ok">{t('přímo z Google')}</Badge>{:else if r.via === 'n8n'}<Badge>{t('přes n8n')}</Badge>{/if}
      </p>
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
  {#if direct}
    <div class="direct">
      <Card title={t('Přímé čtení z Google')} sub={t('Peaka čte tabulku sama každou hodinu, bez n8n. Stahuje jen listy plánu, dotazníku, poznámek a plateb.')}>
        {#if direct.key_error}
          <Notice tone="bad">{ts(direct.key_error)}</Notice>
        {:else if direct.client_email && direct.spreadsheet_set}
          <p class="row"><Badge tone="ok" icon="circle-check">{t('Zapnuto')}</Badge> <span class="muted small">{t('servisní účet')} <code>{direct.client_email}</code></span></p>
        {:else}
          <ol class="steps">
            <li class={{ done: direct.key_set }}>
              {t('V Google Cloud Console vytvoř projekt, zapni Google Sheets API a vytvoř servisní účet s klíčem JSON.')}
              {t('Soubor dej na NAS do složky se tajnými soubory a nastav cestu v')} <code>GOOGLE_SERVICE_ACCOUNT_FILE</code> {t('(viz deploy/README.md).')}
            </li>
            <li>
              {t('Požádej trenérku, ať tabulku nasdílí e-mailu servisního účtu jen pro čtení')}{#if direct.client_email}: <code>{direct.client_email}</code> <Button size="sm" variant="ghost" icon={copied ? 'check' : 'copy'} onclick={() => copy(direct!.client_email!)}>{copied ? t('Zkopírováno') : t('Kopírovat')}</Button>{:else}.{/if}
            </li>
            <li class={{ done: direct.spreadsheet_set }}>
              {t('Adresu tabulky vlož do nastavení modulu Tabulka trenérky (Nastavení → Moduly).')}
            </li>
          </ol>
        {/if}
        <p class="muted small">{t('n8n může data posílat dál jako zálohu, oba způsoby jdou stejným importem.')}</p>
      </Card>
    </div>
  {/if}
  <p class="muted small hint">
    {t('Tabulku posílá n8n na')} <code>POST /m/sheet/import</code> {t('s API tokenem s oprávněním')} <code>sheet:write</code>
    {t('(stránka Tokeny). Úpravy plánu v aplikaci Peaka (stav, RPE, vazba na aktivitu) další import nepřepíše.')}
  </p>
{:catch e}
  <Notice tone="bad">{t('Data nejdou načíst: {chyba}', { chyba: e.message })}</Notice>
{/await}

<style>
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
    font-size: var(--fs-2xl);
    font-weight: var(--fw-semibold);
  }
  .stat span {
    font-size: var(--fs-sm);
    color: var(--text-2);
  }
  .stat.warn b {
    color: var(--warn);
  }
  .small {
    font-size: var(--fs-sm);
  }
  .hint {
    margin: 16px 4px 0;
  }
  .direct {
    margin-top: var(--gap);
  }
  .steps {
    margin: 0 0 var(--sp-3);
    padding-left: 20px;
    display: grid;
    gap: var(--sp-2);
  }
  .steps .done {
    color: var(--text-2);
  }
  .steps .done::marker {
    content: '✓  ';
    color: var(--ok);
  }
  .row {
    display: flex;
    gap: var(--sp-2);
    align-items: center;
    flex-wrap: wrap;
    margin: 0 0 var(--sp-3);
  }
  code {
    word-break: break-all;
  }
</style>
