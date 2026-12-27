<script lang="ts">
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
    if (!confirm(`Smazat aktivitu „${it.name}“ z ${dm(it.date)}?`)) return;
    try {
      await del(`/m/fit-import/data/${encodeURIComponent(it.id)}`);
      reload++;
    } catch (e) {
      error = (e as Error).message;
    }
  }

  const km = (m: number | null) => (m ? `${num(m / 1000, 2)} km` : '');
</script>

<header class="head">
  <h1>Import souboru</h1>
  <p class="muted">Aktivita ze souboru .fit (z hodinek) nebo .gpx (trasa), i bez Garmin účtu. Stejný soubor podruhé nic nezdvojí.</p>
</header>

{#if error}
  <div class="card err">Import nejde načíst: {error}</div>
{/if}

{#if data?.can_write}
  <section class="card">
    <h2>Nahrát soubor</h2>
    <label class="drop">
      <input bind:this={input} type="file" accept=".fit,.gpx,application/gpx+xml,application/octet-stream" multiple disabled={busy} onchange={(e) => send((e.currentTarget as HTMLInputElement).files)} />
      <span>{busy ? 'Načítám…' : 'Vyber jeden nebo víc souborů .fit / .gpx'}</span>
    </label>
    {#if results.length}
      <ul class="results" aria-live="polite">
        {#each results as r (r.file)}
          <li class={r.err ? 'bad' : 'good'}>
            <b>{r.file}</b>:
            {#if r.ok}
              {r.ok.already ? 'už byla nahraná, aktualizováno' : 'uloženo'} –
              <a href="/app/aktivity/{encodeURIComponent(r.ok.id)}" onclick={link}>{r.ok.name}</a>, {r.ok.start}{r.ok.distance_m ? `, ${km(r.ok.distance_m)}` : ''}{r.ok.duration_s ? `, ${duration(r.ok.duration_s)}` : ''}
              <span class="muted">({r.ok.points} bodů trasy, {r.ok.laps} kol)</span>
            {:else}
              {r.err}
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
    <p class="muted small">
      Když stejnou aktivitu stáhne i Garmin, v přehledech se ukáže jen jednou (vyhrává zdroj výš v pořadí důvěry v Modulech).
    </p>
  </section>
{/if}

{#if data}
  <section class="card">
    <h2>Nahrané aktivity</h2>
    {#if data.items.length}
      <table class="table">
        <thead><tr><th>Den</th><th>Aktivita</th><th class="num">Vzdálenost</th><th class="num">Čas</th><th></th></tr></thead>
        <tbody>
          {#each data.items as it (it.id)}
            <tr>
              <td>{dm(it.date)}</td>
              <td><a href="/app/aktivity/{encodeURIComponent(it.id)}" onclick={link}>{it.name}</a></td>
              <td class="num">{km(it.distance_m)}</td>
              <td class="num">{it.duration_s ? duration(it.duration_s) : ''}</td>
              <td>{#if data.can_write}<button class="link" onclick={() => remove(it)}>Smazat</button>{/if}</td>
            </tr>
          {/each}
        </tbody>
      </table>
    {:else}
      <p class="muted">Zatím nic. Nahraj soubor výš.</p>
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
    color: var(--bad, #b91c1c);
  }
  section + section {
    margin-top: 16px;
  }
</style>
