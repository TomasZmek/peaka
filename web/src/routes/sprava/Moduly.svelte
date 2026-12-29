<script lang="ts">
  import { t, ts } from '../../lib/i18n.svelte';
  import { del, get, post } from '../../lib/api';
  import SettingsTabs from '../../components/SettingsTabs.svelte';

  type Cfg = { key: string; label: string; env: string; secret: boolean; required: boolean; set: boolean; value: string; fallback: string; tail: string; from_env: boolean };
  type Mod = { id: string; name: string; version: number; description: string; state: 'enabled' | 'disabled' | 'error'; error: string | null; capabilities: string[]; config: Cfg[] };
  type Data = { modules: Mod[]; trust: string[]; can_manage: boolean; can_config: boolean };

  let data = $state<Data | null>(null);
  let error = $state('');
  let msg = $state<{ id: string; text: string; ok: boolean } | null>(null);
  let busy = $state('');
  let forms = $state<Record<string, Record<string, string>>>({});
  let trust = $state<string[]>([]);
  let newSource = $state('');

  function apply(d: Data) {
    data = d;
    trust = [...d.trust];
    // tajné položky začínají prázdné: prázdná = beze změny, API je nikdy nevrací
    forms = Object.fromEntries(d.modules.map((m) => [m.id, Object.fromEntries(m.config.map((c) => [c.key, c.secret ? '' : c.value]))]));
  }
  get<Data>('/api/v1/moduly').then(apply, (e) => (error = e.message));

  async function act(id: string, url: string, body?: unknown, ok = t('Uloženo.')) {
    busy = id;
    msg = null;
    try {
      apply(await post<Data>(url, body));
      const m = data?.modules.find((x) => x.id === id);
      msg = m?.state === 'error' ? { id, text: t('Modul se nepodařilo zapnout: {chyba}', { chyba: m.error ?? '' }), ok: false } : { id, text: ok, ok: true };
    } catch (e) {
      msg = { id, text: (e as Error).message, ok: false };
    } finally {
      busy = '';
    }
  }
  const toggle = (m: Mod) => act(m.id, `/api/v1/moduly/${m.id}/${m.state === 'disabled' ? 'zapnout' : 'vypnout'}`, undefined, m.state === 'disabled' ? t('Modul zapnut.') : t('Modul vypnut.'));
  const saveCfg = (m: Mod, e: SubmitEvent) => (e.preventDefault(), act(m.id, `/api/v1/moduly/${m.id}/nastaveni`, forms[m.id]));
  async function clearSecret(m: Mod, c: Cfg) {
    if (!confirm(t('Smazat uložený údaj „{nazev}“?', { nazev: ts(c.label) }))) return;
    busy = m.id;
    msg = null;
    try {
      apply(await del<Data>(`/api/v1/moduly/${m.id}/nastaveni/${c.key}`));
      msg = { id: m.id, text: t('Smazáno.'), ok: true };
    } catch (e) {
      msg = { id: m.id, text: (e as Error).message, ok: false };
    } finally {
      busy = '';
    }
  }
  function move(i: number, d: number) {
    const j = i + d;
    if (j < 0 || j >= trust.length) return;
    [trust[i], trust[j]] = [trust[j], trust[i]];
  }
  function addSource(e: SubmitEvent) {
    e.preventDefault();
    const s = newSource.trim();
    if (s && !trust.includes(s)) trust.push(s);
    newSource = '';
  }
  const stateLabel = $derived({ enabled: t('zapnutý'), disabled: t('vypnutý'), error: t('chyba') });
</script>

<SettingsTabs />

<h1>{t('Moduly')}</h1>
<p class="muted lead">{t('Co Peaka umí navíc. Vypnutý modul nic nedělá a z menu zmizí; data mu zůstanou.')}</p>

{#if error}
  <div class="card err">{t('Moduly nejdou načíst: {chyba}', { chyba: error })}</div>
{:else if !data}
  <div class="card sk" aria-busy="true"></div>
{:else}
  {#if !data.modules.length}
    <div class="card empty muted">{t('Žádné moduly nejsou nainstalované. Jádro funguje i bez nich.')}</div>
  {/if}
  <div class="list">
    {#each data.modules as m (m.id)}
      <section class={['card', 'mod', m.state]}>
        <header>
          <div>
            <h2>{ts(m.name)} <span class="muted ver">{m.id} · v{m.version}</span></h2>
            <p class="muted">{ts(m.description)}</p>
          </div>
          <div class="right">
            <span class={['badge', m.state]}>{stateLabel[m.state]}</span>
            {#if data.can_manage}
              <button class={['btn', { 'btn-primary': m.state === 'disabled' }]} disabled={busy === m.id} onclick={() => toggle(m)}>
                {m.state === 'disabled' ? t('Zapnout') : t('Vypnout')}
              </button>
            {/if}
          </div>
        </header>
        {#if m.error}<p class="err small">{ts(m.error)}</p>{/if}
        {#if m.capabilities.length}
          <p class="caps">{#each m.capabilities as c (c)}<span class="chip">{ts(c)}</span>{/each}</p>
        {/if}
        {#if m.config.length}
          <form class="cfg" onsubmit={(e) => saveCfg(m, e)}>
            {#each m.config as c (c.key)}
              <div class="row">
                <span class="lbl">{ts(c.label)}{#if c.required}<span class="req" title={t('povinné')}> *</span>{/if}</span>
                {#if c.secret && c.from_env}
                  <span>
                    <span class="ok">{t('nastaveno')}</span>
                    <span class="muted small">{t('v .env, má přednost před webem:')} <code>{c.env}</code></span>
                  </span>
                {:else if c.secret}
                  <span class="field">
                    <input
                      type="password"
                      autocomplete="off"
                      bind:value={forms[m.id][c.key]}
                      placeholder={c.tail ? t('uloženo {konec}, nový přepíše', { konec: c.tail }) : t('nezadáno')}
                      disabled={!data.can_config}
                      aria-label={ts(c.label)}
                    />
                    <span class="muted small">
                      {#if c.tail}<span class="ok">{t('uloženo {konec}', { konec: c.tail })}</span>{:else}<b class="bad">{t('chybí')}</b>{/if}
                      · {t('tajné, web ukáže jen konec; jde zadat i v')} <code>.env</code> {t('jako')} <code>{c.env}</code>
                      {#if c.tail && data.can_config}<button type="button" class="linkbtn" disabled={busy === m.id} onclick={() => clearSecret(m, c)}>{t('smazat')}</button>{/if}
                    </span>
                  </span>
                {:else}
                  <span class="field">
                    <input bind:value={forms[m.id][c.key]} placeholder={c.fallback} disabled={!data.can_config} aria-label={ts(c.label)} />
                    <span class="muted small">{t('prázdné =')} <code>{c.env}</code>{c.fallback ? ` (${c.fallback})` : ''}</span>
                  </span>
                {/if}
              </div>
            {/each}
            {#if data.can_config && m.config.some((c) => !(c.secret && c.from_env))}
              <div><button class="btn" disabled={busy === m.id}>{t('Uložit nastavení')}</button></div>
            {/if}
          </form>
        {/if}
        {#if msg && msg.id === m.id}<p class={['small', msg.ok ? 'ok' : 'err']} role="status">{msg.text}</p>{/if}
      </section>
    {/each}
  </div>

  <section class="card">
    <h2>{t('Pořadí důvěry zdrojů')}</h2>
    <p class="muted small">{t('Když stejný běh nebo den přijde z více zdrojů, použije se ten výš v seznamu.')}</p>
    <ol class="trust">
      {#each trust as s, i (s)}
        <li>
          <span class="n">{i + 1}.</span>
          <code>{s}</code>
          {#if data.can_manage}
            <span class="arrows">
              <button class="icon" aria-label={t('Posunout {zdroj} výš', { zdroj: s })} disabled={i === 0} onclick={() => move(i, -1)}>↑</button>
              <button class="icon" aria-label={t('Posunout {zdroj} níž', { zdroj: s })} disabled={i === trust.length - 1} onclick={() => move(i, 1)}>↓</button>
              <button class="icon" aria-label={t('Odebrat {zdroj}', { zdroj: s })} onclick={() => trust.splice(i, 1)}>×</button>
            </span>
          {/if}
        </li>
      {/each}
    </ol>
    {#if data.can_manage}
      <div class="trust-actions">
        <form onsubmit={addSource}><input bind:value={newSource} placeholder={t('zdroj, např. garmin-bridge')} aria-label={t('Nový zdroj')} /> <button class="btn">{t('Přidat')}</button></form>
        <button class="btn btn-primary" disabled={busy === 'trust'} onclick={() => act('trust', '/api/v1/moduly/duvera', { trust }, t('Pořadí uloženo.'))}>{t('Uložit pořadí')}</button>
      </div>
      {#if msg && msg.id === 'trust'}<p class={['small', msg.ok ? 'ok' : 'err']} role="status">{msg.text}</p>{/if}
    {/if}
  </section>
{/if}

<style>
  h1 {
    margin: 0 0 4px;
  }
  .lead {
    margin: 0 0 20px;
  }
  h2 {
    font-size: 1.0625rem;
    margin: 0;
  }
  .ver {
    font-weight: 400;
    font-size: 0.8125rem;
    margin-left: 6px;
  }
  .list {
    display: grid;
    gap: 12px;
    margin-bottom: var(--gap);
  }
  .mod header {
    display: flex;
    justify-content: space-between;
    gap: 16px;
    align-items: flex-start;
  }
  .mod header p {
    margin: 4px 0 0;
    font-size: 0.875rem;
  }
  .mod.disabled h2 {
    color: var(--text-2);
  }
  .right {
    display: flex;
    gap: 10px;
    align-items: center;
    flex-shrink: 0;
  }
  .badge {
    font-size: 0.75rem;
    padding: 3px 10px;
    border-radius: 999px;
    background: var(--line-soft);
    color: var(--text-2);
  }
  .badge.enabled {
    background: color-mix(in srgb, var(--ok) 15%, transparent);
    color: var(--ok);
  }
  .badge.error {
    background: color-mix(in srgb, var(--bad) 15%, transparent);
    color: var(--bad);
  }
  .caps {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin: 12px 0 0;
  }
  .chip {
    font-size: 0.75rem;
    padding: 2px 8px;
    border-radius: 6px;
    border: 1px solid var(--line);
    color: var(--text-2);
  }
  .cfg {
    margin-top: 14px;
    padding-top: 14px;
    border-top: 1px solid var(--line-soft);
    display: grid;
    gap: 10px;
  }
  .row {
    display: grid;
    grid-template-columns: minmax(120px, 200px) minmax(0, 1fr);
    gap: 12px;
    align-items: baseline;
    font-size: 0.875rem;
  }
  .lbl {
    color: var(--text-2);
  }
  .req {
    color: var(--bad);
  }
  .field {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 10px;
    align-items: baseline;
  }
  input {
    font: inherit;
    font-size: 0.875rem;
    padding: 7px 10px;
    border: 1px solid var(--line);
    border-radius: var(--radius-sm);
    background: var(--surface);
    color: var(--text);
    min-width: 0;
    width: min(320px, 100%);
  }
  code {
    font-size: 0.8125rem;
  }
  .small {
    font-size: 0.8125rem;
  }
  .ok {
    color: var(--ok);
  }
  .bad,
  .err {
    color: var(--bad);
  }
  .trust {
    list-style: none;
    padding: 0;
    margin: 12px 0;
    max-width: 480px;
  }
  .trust li {
    display: flex;
    gap: 10px;
    align-items: center;
    padding: 6px 0;
    border-top: 1px solid var(--line-soft);
  }
  .n {
    width: 1.5em;
    color: var(--muted);
    font-family: var(--font-num);
  }
  .arrows {
    margin-left: auto;
    display: flex;
    gap: 4px;
  }
  .icon {
    width: 30px;
    height: 30px;
    border-radius: 8px;
    border: 1px solid var(--line);
    background: var(--surface);
    color: var(--text);
    cursor: pointer;
  }
  .icon:disabled {
    opacity: 0.35;
    cursor: default;
  }
  .trust-actions {
    display: flex;
    gap: 12px;
    flex-wrap: wrap;
    justify-content: space-between;
    align-items: center;
  }
  .trust-actions input {
    width: 240px;
  }
  .empty {
    padding: 28px;
    text-align: center;
    margin-bottom: var(--gap);
  }
  .sk {
    height: 400px;
  }
  @media (max-width: 640px) {
    .mod header {
      flex-direction: column;
    }
    .row {
      grid-template-columns: 1fr;
      gap: 4px;
    }
  }
  .linkbtn {
    background: none;
    border: 0;
    padding: 0 0 0 6px;
    color: var(--bad);
    cursor: pointer;
    font: inherit;
    text-decoration: underline;
  }
</style>
