<script lang="ts">
  import { del, get, post } from '../lib/api';

  type Link = { id: string; other: string; athlete: number; active: boolean; incoming: boolean; requested_by: string; created: number };
  type Data = { side: 'coach' | 'athlete' | 'none'; links: Link[]; athletes: { id: number; label: string }[]; current: number };

  let data = $state<Data | null>(null);
  let error = $state('');
  let msg = $state<{ text: string; ok: boolean } | null>(null);
  let busy = $state(false);
  let q = $state('');
  let found = $state<string[]>([]);
  get<Data>('/api/v1/ucet/spoluprace').then((d) => (data = d), (e) => (error = e.message));

  const other = $derived(data?.side === 'coach' ? 'sportovce' : 'trenéra');
  const active = $derived(data?.links.filter((l) => l.active) ?? []);
  const incoming = $derived(data?.links.filter((l) => !l.active && l.incoming) ?? []);
  const outgoing = $derived(data?.links.filter((l) => !l.active && !l.incoming) ?? []);

  async function run(p: Promise<Data>, ok: string) {
    busy = true;
    msg = null;
    try {
      data = await p;
      msg = { text: ok, ok: true };
    } catch (e) {
      msg = { text: (e as Error).message, ok: false };
    } finally {
      busy = false;
    }
  }

  let timer: ReturnType<typeof setTimeout> | undefined;
  function search() {
    clearTimeout(timer);
    const term = q.trim();
    if (term.length < 2) {
      found = [];
      return;
    }
    timer = setTimeout(async () => {
      try {
        found = (await get<{ names: string[] }>(`/api/v1/ucet/hledat?q=${encodeURIComponent(term)}`)).names;
      } catch {
        found = [];
      }
    }, 250);
  }
  async function request(name: string) {
    await run(post<Data>('/api/v1/ucet/spoluprace', { name }), `Žádost pro ${name} odeslána, čeká na schválení.`);
    q = '';
    found = [];
  }
  const accept = (l: Link) => run(post<Data>(`/api/v1/ucet/spoluprace/${l.id}/prijmout`), `Spolupráce s ${l.other} začala.`);
  function remove(l: Link, what: string) {
    if (!confirm(`${what}: ${l.other}?`)) return;
    run(del<Data>(`/api/v1/ucet/spoluprace/${l.id}`), 'Hotovo.');
  }
</script>

{#if error}
  <section class="card msg-err">Spolupráci nejde načíst: {error}</section>
{:else if data && data.side !== 'none'}
  <section class="card">
    <h2>{data.side === 'coach' ? 'Moji sportovci' : 'Moji trenéři'}</h2>
    <p class="muted small lead">
      {#if data.side === 'coach'}
        Sportovec musí tvou žádost schválit. Pak jeho data vidíš (a smíš zapisovat do plánu) a přepínáš mezi sportovci v menu.
      {:else}
        Trenér musí tvou žádost schválit, stejně tak schvaluješ ty jeho. Trenér vidí tvá data a smí zapisovat do plánu, nic jiného.
        Spolupráci můžeš kdykoli ukončit.
      {/if}
    </p>

    {#if incoming.length}
      <h3>Čeká na tvé schválení</h3>
      <ul class="list">
        {#each incoming as l (l.id)}
          <li>
            <b>{l.other}</b>
            <span class="acts">
              <button class="btn sm btn-primary" disabled={busy} onclick={() => accept(l)}>Přijmout</button>
              <button class="btn sm" disabled={busy} onclick={() => remove(l, 'Odmítnout žádost')}>Odmítnout</button>
            </span>
          </li>
        {/each}
      </ul>
    {/if}

    {#if active.length}
      <h3>Spolupráce</h3>
      <ul class="list">
        {#each active as l (l.id)}
          <li>
            <b>{l.other}</b>{#if data.side === 'coach' && l.athlete === data.current}<span class="muted small"> (právě zobrazený)</span>{/if}
            <span class="acts"><button class="btn sm btn-danger" disabled={busy} onclick={() => remove(l, 'Ukončit spolupráci')}>Ukončit</button></span>
          </li>
        {/each}
      </ul>
    {:else if !incoming.length}
      <p class="muted small">Zatím žádná spolupráce.</p>
    {/if}

    {#if outgoing.length}
      <h3>Odeslané žádosti</h3>
      <ul class="list">
        {#each outgoing as l (l.id)}
          <li>
            <span><b>{l.other}</b> <span class="muted small">čeká na schválení</span></span>
            <span class="acts"><button class="btn sm" disabled={busy} onclick={() => remove(l, 'Zrušit žádost')}>Zrušit</button></span>
          </li>
        {/each}
      </ul>
    {/if}

    <h3>Přidat {other}</h3>
    <label class="f">Jméno účtu (aspoň 2 znaky)
      <input class="input" bind:value={q} oninput={search} autocomplete="off" placeholder="hledat {other}" />
    </label>
    {#if found.length}
      <ul class="list">
        {#each found as name (name)}
          <li><b>{name}</b><span class="acts"><button class="btn sm" disabled={busy} onclick={() => request(name)}>Poslat žádost</button></span></li>
        {/each}
      </ul>
    {:else if q.trim().length >= 2}
      <p class="muted small">Nikdo takový.</p>
    {/if}
    {#if msg}<p class={['small', msg.ok ? 'msg-ok' : 'msg-err']} role="status">{msg.text}</p>{/if}
  </section>
{/if}

<style>
  section {
    margin-bottom: var(--gap);
  }
  h2 {
    font-size: 0.9375rem;
    margin: 0 0 4px;
  }
  h3 {
    font-size: 0.875rem;
    margin: 16px 0 6px;
  }
  .lead {
    margin: 0 0 8px;
  }
  .small {
    font-size: 0.8125rem;
  }
  .list {
    list-style: none;
    padding: 0;
    margin: 0;
  }
  .list li {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 6px 0;
    border-bottom: 1px solid var(--line);
  }
  .acts {
    display: flex;
    gap: 6px;
  }
  .sm {
    font-size: 0.8125rem;
    padding: 5px 10px;
  }
</style>
