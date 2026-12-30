<script lang="ts">
  import { Notice, PageHeader } from '../../lib/ui';
  import { t, tn } from '../../lib/i18n.svelte';
  import { get, del, upload } from '../../lib/api';
  import { num, duration, dm } from '../../lib/format';
  import { link } from '../../lib/router.svelte';

  type Item = { id: string; date: string; name: string; type: string; distance_m: number | null; duration_s: number | null };
  type Data = { items: Item[]; can_write: boolean };
  type Imported = Item & { start: string; points: number; laps: number; already: boolean };

  let data = $state<Data | null>(null);
  let error = $state('');
  let reload = $state(0);
  $effect(() => {
    void reload;
    get<Data>('/m/fit-import/data')
      .then((d) => ((data = d), (error = '')))
      .catch((e) => (error = e.message));
  });

  let busy = $state(false);
  let results = $state<{ file: string; ok?: Imported; err?: string }[]>([]);
  let input = $state<HTMLInputElement>();

  async function send(files: FileList | null) {
    if (!files?.length) return;
    busy = true;
    results = [];
    for (const f of Array.from(files)) {
      try {
        const ok = await upload<Imported>('/m/fit-import/import', f);
        results = [...results, { file: f.name, ok }];
      } catch (e) {
        results = [...results, { file: f.name, err: (e as Error).message }];
      }
    }
    busy = false;
    if (input) input.value = '';
    reload++;
  }

  async function remove(it: Item) {
    if (!confirm(t('Smazat aktivitu „{nazev}“ z {datum}?', { nazev: it.name, datum: dm(it.date) }))) return;
    try {
      await del(`/m/fit-import/data/${encodeURIComponent(it.id)}`);
      reload++;
    } catch (e) {
      error = (e as Error).message;
    }
  }

  const km = (m: number | null) => (m ? `${num(m / 1000, 2)} km` : '');
</script>

<PageHeader title={t('Import souboru')} subtitle={t('Aktivita ze souboru .fit (z hodinek) nebo .gpx (trasa), i bez Garmin účtu. Stejný soubor podruhé nic nezdvojí.')} />

{#if error}
  <Notice tone="bad">{t('Import nejde načíst: {chyba}', { chyba: error })}</Notice>
{/if}

{#if data?.can_write}
  <section class="card">
    <h2>{t('Nahrát soubor')}</h2>
    <label class="drop">
      <input bind:this={input} type="file" accept=".fit,.gpx,application/gpx+xml,application/octet-stream" multiple disabled={busy} onchange={(e) => send((e.currentTarget as HTMLInputElement).files)} />
      <span>{busy ? t('Načítám…') : t('Vyber jeden nebo víc souborů .fit / .gpx')}</span>
    </label>
    {#if results.length}
      <ul class="results" aria-live="polite">
        {#each results as r (r.file)}
          <li class={r.err ? 'bad' : 'good'}>
            <b>{r.file}</b>:
            {#if r.ok}
              {r.ok.already ? t('už byla nahraná, aktualizováno') : t('uloženo')} –
              <a href="/app/aktivity/{encodeURIComponent(r.ok.id)}" onclick={link}>{r.ok.name}</a>, {r.ok.start}{r.ok.distance_m ? `, ${km(r.ok.distance_m)}` : ''}{r.ok.duration_s ? `, ${duration(r.ok.duration_s)}` : ''}
              <span class="muted">({tn('{n} bod trasy', '{n} bodů trasy', r.ok.points)}, {tn('{n} kolo', '{n} kol', r.ok.laps)})</span>
            {:else}
              {r.err}
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
    <p class="muted small">
      {t('Když stejnou aktivitu stáhne i Garmin, v přehledech se ukáže jen jednou (vyhrává zdroj výš v pořadí důvěry v Modulech).')}
    </p>
  </section>
{/if}

{#if data}
  <section class="card">
    <h2>{t('Nahrané aktivity')}</h2>
    {#if data.items.length}
      <table class="table">
        <thead><tr><th>{t('Den')}</th><th>{t('Aktivita')}</th><th class="num">{t('Vzdálenost')}</th><th class="num">{t('Čas')}</th><th></th></tr></thead>
        <tbody>
          {#each data.items as it (it.id)}
            <tr>
              <td>{dm(it.date)}</td>
              <td><a href="/app/aktivity/{encodeURIComponent(it.id)}" onclick={link}>{it.name}</a></td>
              <td class="num">{km(it.distance_m)}</td>
              <td class="num">{it.duration_s ? duration(it.duration_s) : ''}</td>
              <td>{#if data.can_write}<button class="link" onclick={() => remove(it)}>{t('Smazat')}</button>{/if}</td>
            </tr>
          {/each}
        </tbody>
      </table>
    {:else}
      <p class="muted">{t('Zatím nic. Nahraj soubor výš.')}</p>
    {/if}
  </section>
{/if}

<style>
  .drop {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 20px;
    border: 2px dashed var(--line);
    border-radius: var(--radius-sm);
    cursor: pointer;
  }
  .drop span {
    color: var(--muted);
  }
  .results {
    margin: 12px 0 0;
    padding-left: 18px;
  }
  .results .bad {
    color: var(--bad);
  }
  section + section {
    margin-top: 16px;
  }
</style>
