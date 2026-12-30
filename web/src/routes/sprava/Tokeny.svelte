<script lang="ts">
  import { Notice, PageHeader, Skeleton } from '../../lib/ui';
  import { locale, t, ts } from '../../lib/i18n.svelte';
  import { get, post, del } from '../../lib/api';
  import SettingsTabs from '../../components/SettingsTabs.svelte';

  type Token = { id: string; name: string; owner: string; scope: string[]; created: number; expires: number | null; last_used: number };

  let tokens = $state<Token[] | null>(null);
  let error = $state('');
  let msg = $state<{ text: string; ok: boolean } | null>(null);
  let created = $state('');
  let createdScope = $state<string[]>([]);
  let copied = $state(false);
  let busy = $state(false);
  const load = () => get<{ tokens: Token[] }>('/api/v1/tokeny').then((d) => (tokens = d.tokens), (e) => (error = e.message));
  load();

  const when = (ts: number | null) => (!ts ? '–' : new Date(ts * 1000).toLocaleString(locale(), { day: 'numeric', month: 'numeric', year: 'numeric', hour: '2-digit', minute: '2-digit' }));
  const expired = (tk: Token) => tk.expires != null && tk.expires * 1000 < Date.now();

  type Perm = { group: string; perm: string; label: string; allowed: boolean; module?: string };
  let perms = $state<Perm[]>([]);
  get<{ permissions: Perm[] }>('/api/v1/tokeny-opravneni').then((d) => (perms = d.permissions), (e) => (error = e.message));
  // oprávnění modulu: skupina a popis podle přeloženého názvu modulu (#220)
  const groupName = (g: { name: string; items: Perm[] }) => (g.items[0]?.module ? t('Modul {modul}', { modul: ts(g.items[0].module) }) : ts(g.name));
  function permLabel(p: Perm): string {
    if (!p.module) return ts(p.label);
    const modul = ts(p.module);
    switch (p.perm.split(':').pop()) {
      case 'read':
        return t('číst ({modul})', { modul });
      case 'write':
        return t('zapisovat ({modul})', { modul });
      case 'sync':
        return t('synchronizovat ({modul})', { modul });
      default:
        return t('použít ({modul})', { modul });
    }
  }
  const groups = $derived([...new Set(perms.map((p) => p.group))].map((g) => ({ name: g, items: perms.filter((p) => p.group === g) })));

  // nic předvyplněného: oprávnění se vždy vybírají vědomě (#116)
  const empty = () => ({ name: '', picked: [] as string[], extra: '', days: 365 });
  let f = $state(empty());
  const scope = $derived([...f.picked, ...f.extra.split(',').map((s) => s.trim()).filter(Boolean)]);
  async function create(e: SubmitEvent) {
    e.preventDefault();
    msg = null;
    created = '';
    copied = false;
    busy = true;
    try {
      const r = await post<{ id: string; value: string }>('/api/v1/tokeny', { name: f.name, days: f.days, scope });
      created = r.value;
      createdScope = scope;
      f = empty();
      await load();
    } catch (err) {
      msg = { text: (err as Error).message, ok: false };
    } finally {
      busy = false;
    }
  }
  async function revoke(tk: Token) {
    if (!confirm(t('Zrušit token {nazev}? Co ho používá, přestane fungovat.', { nazev: tk.name }))) return;
    msg = null;
    try {
      await del('/api/v1/tokeny/' + encodeURIComponent(tk.id));
      msg = { text: t('Token {nazev} zrušen.', { nazev: tk.name }), ok: true };
      await load();
    } catch (err) {
      msg = { text: (err as Error).message, ok: false };
    }
  }
  async function copy() {
    await navigator.clipboard.writeText(created);
    copied = true;
  }
</script>

<SettingsTabs />

<PageHeader title={t('API tokeny')}>
  {#snippet meta()}
    {t('Pro stroje (n8n, skripty). Token nesmí víc než role uživatele, který ho vytvořil, a jen v rozsahu svých oprávnění. Posílá se v hlavičce:')} <code>Authorization: Bearer &lt;token&gt;</code>
  {/snippet}
</PageHeader>

{#if created}
  <div class="card notice created" role="status">
    <p><b>{t('Hodnota nového tokenu.')}</b> {t('Ukazuje se jen teď, ulož ji třeba do credentialu v n8n jako hlavičku:')} <code>Authorization: Bearer …</code></p>
    <p class="small">{t('Oprávnění:')} {#each createdScope as s (s)}<code class="chip">{s}</code> {/each}</p>
    <p class="val"><code>{created}</code> <button class="btn btn-sm" onclick={copy}>{copied ? t('Zkopírováno') : t('Kopírovat')}</button></p>
  </div>
{/if}
{#if msg}<p class={['card', msg.ok ? 'msg-ok' : 'msg-err']} role="status">{msg.text}</p>{/if}

{#if error}
  <Notice tone="bad">{t('Tokeny nejdou načíst: {chyba}', { chyba: error })}</Notice>
{:else if !tokens}
  <div aria-busy="true"><Skeleton height="240px" /></div>
{:else}
  <section class="card">
    {#if !tokens.length}
      <p class="muted">{t('Žádné tokeny.')}</p>
    {:else}
      <div class="scroll-x">
        <table class="tbl">
          <thead><tr><th>{t('Název')}</th><th>{t('Vlastník')}</th><th>{t('Oprávnění')}</th><th>{t('Vytvořen')}</th><th>{t('Platí do')}</th><th>{t('Naposledy')}</th><th></th></tr></thead>
          <tbody>
            {#each tokens as tk (tk.id)}
              <tr>
                <td><b>{tk.name}</b></td>
                <td>{tk.owner}</td>
                <td><span class="scopes">{#each tk.scope as s (s)}<code class="chip">{s}</code>{/each}</span></td>
                <td class="nw">{when(tk.created)}</td>
                <td class={['nw', { 'msg-err': expired(tk) }]}>{tk.expires ? when(tk.expires) : t('bez omezení')}</td>
                <td class="nw">{when(tk.last_used)}</td>
                <td><button class="btn btn-sm btn-danger" onclick={() => revoke(tk)}>{t('Zrušit')}</button></td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {/if}
  </section>

  <section class="card">
    <h2>{t('Nový token')}</h2>
    <form onsubmit={create}>
      <div class="form-row">
        <label class="f grow">{t('Název')}<input class="input" bind:value={f.name} placeholder={t('n8n tabulka trenérky')} required /></label>
        <label class="f">{t('Platnost (dní, 0 = bez omezení)')}<input class="input days" type="number" min="0" bind:value={f.days} /></label>
      </div>
      <fieldset>
        <legend>{t('Oprávnění')} <span class="muted">{t('(vyber, co má token smět; nic není předvyplněné)')}</span></legend>
        {#each groups as g (g.name)}
          <details class="grp" open={!g.name.startsWith('Zápis do tabulek')}>
            <summary>{groupName(g)} {#if g.items.some((p) => f.picked.includes(p.perm))}<span class="count">{g.items.filter((p) => f.picked.includes(p.perm)).length}</span>{/if}</summary>
            <div class="perms">
              {#each g.items as p (p.perm)}
                <label class={['perm', { off: !p.allowed }]} title={p.allowed ? '' : t('tvoje role tohle nesmí, token to nedostane')}>
                  <input type="checkbox" value={p.perm} bind:group={f.picked} disabled={!p.allowed} />
                  <code>{p.perm}</code> <span class="muted">{permLabel(p)}</span>
                </label>
              {/each}
            </div>
          </details>
        {/each}
        <label class="f">{t('Jiné (nepovinné, oddělená čárkou, např. „plan:*“ = vše v oblasti)')}<input class="input" bind:value={f.extra} /></label>
      </fieldset>
      <div class="foot">
        <span class="muted small">{#if scope.length}{t('Token dostane:')} {#each scope as s (s)}<code class="chip">{s}</code> {/each}{:else}{t('Vyber aspoň jedno oprávnění.')}{/if}</span>
        <button class="btn btn-primary" disabled={busy || !scope.length}>{t('Vytvořit')}</button>
      </div>
    </form>
  </section>
{/if}

<style>
  /* dlouhé cesty endpointů (POST /api/ingest/…) se na telefonu zalomí */
  .perm .muted {
    overflow-wrap: anywhere;
    min-width: 0;
  }
  h2 {
    font-size: var(--fs-base);
    margin: 0 0 12px;
  }
  section,
  .card {
    margin-bottom: var(--gap);
  }
  .created p {
    margin: 0;
  }
  .val {
    margin-top: 8px !important;
    display: flex;
    gap: 10px;
    align-items: center;
    flex-wrap: wrap;
  }
  fieldset {
    min-width: 0;
    border: 0;
    padding: 0;
    margin: 12px 0 0;
    display: grid;
    gap: 8px;
  }
  legend {
    font-weight: var(--fw-semibold);
    font-size: var(--fs-md);
    margin-bottom: 6px;
  }
  .grp summary {
    cursor: pointer;
    font-size: var(--fs-md);
    font-weight: var(--fw-medium);
    padding: 4px 0;
  }
  .count {
    font-size: var(--fs-xs);
    background: var(--accent);
    color: #fff;
    border-radius: var(--r-full);
    padding: 0 7px;
    margin-left: 4px;
  }
  .perms {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(min(340px, 100%), 1fr));
    gap: 4px 16px;
    padding: 4px 0 8px 4px;
  }
  .perm {
    display: flex;
    gap: 8px;
    align-items: baseline;
    font-size: var(--fs-md);
    cursor: pointer;
  }
  .perm.off {
    opacity: 0.5;
    cursor: not-allowed;
  }
  .foot {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 12px;
    flex-wrap: wrap;
    margin-top: 12px;
  }
  .scopes {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }
  .chip {
    font-size: var(--fs-xs);
    padding: 1px 6px;
    border-radius: var(--r-xs);
    background: var(--line-soft);
  }
  .nw {
    white-space: nowrap;
  }
  .grow {
    flex: 1;
    min-width: 220px;
  }
  .days {
    width: 110px;
  }
  .small {
    font-size: var(--fs-sm);
  }
</style>
