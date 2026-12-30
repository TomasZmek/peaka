<script lang="ts">
  import Avatar from './Avatar.svelte';
  import { t } from '../lib/i18n.svelte';
  import { del, get, post } from '../lib/api';

  type Link = { id: string; other: string; athlete: number; active: boolean; incoming: boolean; requested_by: string; created: number; avatar: string | null };
  type Data = { side: 'coach' | 'athlete' | 'none'; links: Link[]; athletes: { id: number; label: string }[]; current: number };

  let data = $state<Data | null>(null);
  let error = $state('');
  let msg = $state<{ text: string; ok: boolean } | null>(null);
  let busy = $state(false);
  let q = $state('');
  let found = $state<string[]>([]);
  get<Data>('/api/v1/ucet/spoluprace').then((d) => (data = d), (e) => (error = e.message));

  const coach = $derived(data?.side === 'coach');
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
    await run(post<Data>('/api/v1/ucet/spoluprace', { name }), t('Žádost pro {jmeno} odeslána, čeká na schválení.', { jmeno: name }));
    q = '';
    found = [];
  }
  const accept = (l: Link) => run(post<Data>(`/api/v1/ucet/spoluprace/${l.id}/prijmout`), t('Spolupráce s {jmeno} začala.', { jmeno: l.other }));
  function remove(l: Link, what: string) {
    if (!confirm(`${what}: ${l.other}?`)) return;
    run(del<Data>(`/api/v1/ucet/spoluprace/${l.id}`), t('Hotovo.'));
  }
</script>

{#if error}
  <section class="card msg-err">{t('Spolupráci nejde načíst: {chyba}', { chyba: error })}</section>
{:else if data && data.side !== 'none'}
  <section class="card">
    <h2>{data.side === 'coach' ? t('Moji sportovci') : t('Moji trenéři')}</h2>
    <p class="muted small lead">
      {#if data.side === 'coach'}
        {t('Sportovec musí tvou žádost schválit. Pak jeho data vidíš (a smíš zapisovat do plánu) a přepínáš mezi sportovci v menu.')}
      {:else}
        {t('Trenér musí tvou žádost schválit, stejně tak schvaluješ ty jeho. Trenér vidí tvá data a smí zapisovat do plánu, nic jiného.')}
        {t('Spolupráci můžeš kdykoli ukončit.')}
      {/if}
    </p>

    {#if incoming.length}
      <h3>{t('Čeká na tvé schválení')}</h3>
      <ul class="list">
        {#each incoming as l (l.id)}
          <li>
            <span class="who"><Avatar name={l.other} src={l.avatar} size={26} /><b>{l.other}</b></span>
            <span class="acts">
              <button class="btn sm btn-primary" disabled={busy} onclick={() => accept(l)}>{t('Přijmout')}</button>
              <button class="btn btn-sm" disabled={busy} onclick={() => remove(l, t('Odmítnout žádost'))}>{t('Odmítnout')}</button>
            </span>
          </li>
        {/each}
      </ul>
    {/if}

    {#if active.length}
      <h3>{t('Spolupráce')}</h3>
      <ul class="list">
        {#each active as l (l.id)}
          <li>
            <span class="who"><Avatar name={l.other} src={l.avatar} size={26} /><b>{l.other}</b></span>{#if data.side === 'coach' && l.athlete === data.current}<span class="muted small"> {t('(právě zobrazený)')}</span>{/if}
            <span class="acts"><button class="btn btn-sm btn-danger" disabled={busy} onclick={() => remove(l, t('Ukončit spolupráci'))}>{t('Ukončit')}</button></span>
          </li>
        {/each}
      </ul>
    {:else if !incoming.length}
      <p class="muted small">{t('Zatím žádná spolupráce.')}</p>
    {/if}

    {#if outgoing.length}
      <h3>{t('Odeslané žádosti')}</h3>
      <ul class="list">
        {#each outgoing as l (l.id)}
          <li>
            <span class="who"><Avatar name={l.other} src={l.avatar} size={26} /><b>{l.other}</b> <span class="muted small">{t('čeká na schválení')}</span></span>
            <span class="acts"><button class="btn btn-sm" disabled={busy} onclick={() => remove(l, t('Zrušit žádost'))}>{t('Zrušit')}</button></span>
          </li>
        {/each}
      </ul>
    {/if}

    <h3>{coach ? t('Přidat sportovce') : t('Přidat trenéra')}</h3>
    <label class="f">{t('Jméno účtu (aspoň 2 znaky)')}
      <input class="input" bind:value={q} oninput={search} autocomplete="off" placeholder={coach ? t('hledat sportovce') : t('hledat trenéra')} />
    </label>
    {#if found.length}
      <ul class="list">
        {#each found as name (name)}
          <li><b>{name}</b><span class="acts"><button class="btn btn-sm" disabled={busy} onclick={() => request(name)}>{t('Poslat žádost')}</button></span></li>
        {/each}
      </ul>
    {:else if q.trim().length >= 2}
      <p class="muted small">{t('Nikdo takový.')}</p>
    {/if}
    {#if msg}<p class={['small', msg.ok ? 'msg-ok' : 'msg-err']} role="status">{msg.text}</p>{/if}
  </section>
{/if}

<style>
  .who {
    display: inline-flex;
    align-items: center;
    gap: var(--sp-2);
  }
  section {
    margin-bottom: var(--gap);
  }
  h2 {
    font-size: var(--fs-base);
    margin: 0 0 4px;
  }
  h3 {
    font-size: var(--fs-md);
    margin: 16px 0 6px;
  }
  .lead {
    margin: 0 0 8px;
  }
  .small {
    font-size: var(--fs-sm);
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
    font-size: var(--fs-sm);
    padding: 5px 10px;
  }
</style>
