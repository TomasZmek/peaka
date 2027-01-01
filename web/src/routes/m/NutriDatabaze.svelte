<script lang="ts">
  // Ruční import databáze základních potravin z NutriDatabáze (#369): export CSV dostane jen registrovaný
  // uživatel nutridatabaze.cz, proto ho Peaka nestahuje sama. Opakovaný import potraviny aktualizuje.
  import { Card, Notice, PageHeader } from '../../lib/ui';
  import { t, tn } from '../../lib/i18n.svelte';
  import { get, upload } from '../../lib/api';
  import { link } from '../../lib/router.svelte';

  type Data = { count: number; last_import: string | null; can_write: boolean };
  type Skipped = { line: number; name: string; reason: string };
  type Imported = { rows: number; added: number; updated: number; skipped_count: number; skipped: Skipped[] };

  let data = $state<Data | null>(null);
  let error = $state('');
  let reload = $state(0);
  $effect(() => {
    void reload;
    get<Data>('/m/nutridatabaze/data')
      .then((d) => ((data = d), (error = '')))
      .catch((e) => (error = e.message));
  });

  let busy = $state(false);
  let result = $state<Imported | null>(null);
  let failed = $state('');
  let input = $state<HTMLInputElement>();

  async function send(files: FileList | null) {
    const f = files?.[0];
    if (!f) return;
    busy = true;
    result = null;
    failed = '';
    try {
      result = await upload<Imported>('/m/nutridatabaze/import', f);
    } catch (e) {
      failed = (e as Error).message;
    }
    busy = false;
    if (input) input.value = '';
    reload++;
  }

  const when = (s: string | null) => (s ? new Date(s).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' }) : '');
</script>

<PageHeader title={t('Import NutriDatabáze')} subtitle={t('Základní potraviny s ověřenými hodnotami z Databáze složení potravin ČR do tvé databáze pro Jídelníček.')} />

{#if error}
  <Notice tone="bad">{t('Import nejde načíst: {chyba}', { chyba: error })}</Notice>
{/if}

<div class="stack">
  {#if data}
    <Card>
      <h2>{t('Ve tvé databázi')}</h2>
      {#if data.count}
        <p class="big">{tn('{n} potravina z NutriDatabáze', '{n} potravin z NutriDatabáze', data.count)}</p>
        <p class="muted">{t('Poslední import: {kdy}', { kdy: when(data.last_import) })} · <a href="/app/jidlo" onclick={link}>{t('Do Jídelníčku')}</a></p>
      {:else}
        <p class="muted">{t('Zatím nic. Nahraj export níž.')}</p>
      {/if}
    </Card>
  {/if}

  {#if data?.can_write}
    <Card>
      <h2>{t('Nahrát export')}</h2>
      <ol class="steps">
        <li>{t('Přihlas se na nutridatabaze.cz (export dostanou jen registrovaní uživatelé).')}</li>
        <li>{t('Stáhni export dat ve formátu CSV.')}</li>
        <li>{t('Nahraj soubor sem. Novější verzi můžeš nahrát kdykoli: potraviny se aktualizují, nic se nezdvojí a zápisy v deníku zůstanou, jak byly.')}</li>
      </ol>
      <label class={['drop', { busy }]}>
        <input bind:this={input} type="file" accept=".csv,text/csv" disabled={busy} onchange={(e) => send((e.currentTarget as HTMLInputElement).files)} />
        <span>{busy ? t('Načítám…') : t('Vyber soubor .csv z NutriDatabáze')}</span>
      </label>
      {#if failed}<Notice tone="bad">{failed}</Notice>{/if}
      {#if result}
        <Notice tone={result.skipped_count ? 'warn' : 'ok'}>
          {t('Hotovo: {nove} nových, {akt} aktualizováno z {radky} řádků.', { nove: result.added, akt: result.updated, radky: result.rows })}
          {#if result.skipped_count}{tn('{n} řádek přeskočen:', '{n} řádků přeskočeno:', result.skipped_count)}{/if}
        </Notice>
        {#if result.skipped.length}
          <ul class="skipped">
            {#each result.skipped as s (s.line)}
              <li><span class="muted">{t('řádek {n}', { n: s.line })}</span> {s.name || '–'}: {s.reason}</li>
            {/each}
          </ul>
        {/if}
      {/if}
      <p class="muted small">{t('Hodnoty jsou na 100 g jedlého podílu, sacharidy jako na štítku (využitelné). Soubor se nikam neposílá a neukládá, zůstanou jen potraviny. Data patří NutriDatabázi (ÚZEI), používej je podle jejích podmínek.')}</p>
    </Card>
  {/if}
</div>

<style>
  .stack {
    display: grid;
    gap: var(--sp-4);
  }
  h2 {
    margin: 0 0 var(--sp-2);
    font-size: var(--fs-md);
  }
  .big {
    margin: 0;
    font-size: var(--fs-lg);
    font-weight: 600;
  }
  .muted {
    color: var(--muted);
    margin: var(--sp-1) 0 0;
  }
  .small {
    font-size: var(--fs-sm);
  }
  .steps {
    margin: 0 0 var(--sp-3);
    padding-left: 1.3em;
    display: grid;
    gap: var(--sp-1);
  }
  .drop {
    display: flex;
    justify-content: center;
    padding: var(--sp-5) var(--sp-4);
    margin-bottom: var(--sp-3);
    border: 2px dashed var(--line);
    border-radius: var(--r-lg);
    cursor: pointer;
    text-align: center;
  }
  .drop:hover {
    border-color: var(--accent);
  }
  .drop.busy {
    opacity: 0.6;
  }
  .drop input {
    position: absolute;
    width: 1px;
    height: 1px;
    opacity: 0;
  }
  .drop span {
    color: var(--muted);
  }
  .skipped {
    margin: var(--sp-2) 0;
    padding-left: 1.2em;
    font-size: var(--fs-sm);
    max-height: 240px;
    overflow: auto;
  }
</style>
