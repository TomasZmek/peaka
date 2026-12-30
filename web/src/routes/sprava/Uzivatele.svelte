<script lang="ts">
  import Avatar from '../../components/Avatar.svelte';
  import { Notice, PageHeader, Skeleton } from '../../lib/ui';
  import { t, tn, ts } from '../../lib/i18n.svelte';
  import { get, post } from '../../lib/api';
  import SettingsTabs from '../../components/SettingsTabs.svelte';

  type User = { name: string; role: string; role_label: string; active: boolean; locked: boolean; totp: boolean; me: boolean; athlete: number; avatar: string | null };
  type Data = { users: User[]; roles: { id: string; label: string }[]; min_password: number; athletes: number[] };

  let data = $state<Data | null>(null);
  let error = $state('');
  let msg = $state<{ text: string; ok: boolean; password?: string } | null>(null);
  let busy = $state(false);
  const load = () => get<Data>('/api/v1/uzivatele').then((d) => (data = d), (e) => (error = e.message));
  load();

  async function act(u: User, action: string, body?: unknown, confirmText?: string) {
    if (confirmText && !confirm(confirmText)) return;
    msg = null;
    busy = true;
    try {
      const r = await post<{ message: string; password: string | null }>(`/api/v1/uzivatele/${encodeURIComponent(u.name)}/${action}`, body);
      msg = { text: ts(r.message), ok: true, password: r.password ?? undefined };
      await load();
    } catch (e) {
      msg = { text: (e as Error).message, ok: false };
      await load();
    } finally {
      busy = false;
    }
  }

  let f = $state<{ name: string; role: string; password: string; athlete: string }>({ name: '', role: 'viewer', password: '', athlete: '1' });
  const athleteLabel = (a: number) => t('sportovec {cislo}', { cislo: a });
  const athleteBody = (v: string) => ({ athlete: v === 'new' ? 'new' : Number(v) });
  async function create(e: SubmitEvent) {
    e.preventDefault();
    msg = null;
    busy = true;
    try {
      await post('/api/v1/uzivatele', { ...f, ...athleteBody(f.athlete) });
      msg = { text: t('Uživatel {jmeno} vytvořen.', { jmeno: f.name.trim() }), ok: true };
      f = { name: '', role: f.role, password: '', athlete: f.athlete };
      await load();
    } catch (err) {
      msg = { text: (err as Error).message, ok: false };
    } finally {
      busy = false;
    }
  }
  const stav = (u: User) => (!u.active ? t('zablokovaný') : u.locked ? t('dočasně zamčený') : t('aktivní'));
</script>

<SettingsTabs />

<PageHeader title={t('Uživatelé')}>
  {#snippet meta()}
    {t('Kdo se smí přihlásit a co smí. Role: správce = vše; sportovec = vlastní data a synchronizace; trenér = čtení a zápis do plánu; jen čtení = prohlížení.')}
  {t('Každý účet vidí data jednoho sportovce: každý sportovec má vlastní aktivity, plán, nastavení modulů a Garmin.')}
  {/snippet}
</PageHeader>

{#if msg}
  <div class={['card', 'msgbox', msg.ok ? 'msg-ok' : 'msg-err']} role="status">
    {msg.text}
    {#if msg.password}
      <div class="notice">{t('Nové heslo (ukazuje se jen teď, předej ho a nech změnit na stránce Účet):')} <code>{msg.password}</code></div>
    {/if}
  </div>
{/if}

{#if error}
  <Notice tone="bad">{t('Uživatele nejde načíst: {chyba}', { chyba: error })}</Notice>
{:else if !data}
  <div aria-busy="true"><Skeleton height="300px" /></div>
{:else}
  <section class="card">
    <div class="scroll-x">
      <table class="tbl">
        <thead><tr><th>{t('Jméno')}</th><th>{t('Role')}</th><th>{t('Data sportovce')}</th><th>{t('Stav')}</th><th>{t('2FA')}</th><th></th></tr></thead>
        <tbody>
          {#each data.users as u (u.name)}
            <tr>
              <td><span class="who"><Avatar name={u.name} src={u.avatar} size={26} /><b>{u.name}</b></span>{#if u.me} <span class="muted small">{t('(ty)')}</span>{/if}</td>
              <td>
                <select class="input sm" value={u.role} disabled={busy || u.me} aria-label={t('Role uživatele {jmeno}', { jmeno: u.name })} onchange={(e) => act(u, 'role', { role: e.currentTarget.value })}>
                  {#each data.roles as r (r.id)}<option value={r.id}>{ts(r.label)}</option>{/each}
                </select>
              </td>
              <td>
                <select
                  class="input sm"
                  value={String(u.athlete)}
                  disabled={busy}
                  aria-label={t('Sportovec uživatele {jmeno}', { jmeno: u.name })}
                  onchange={(e) => {
                    const v = e.currentTarget.value;
                    const what = v === 'new' ? t('nového (prázdného) sportovce') : athleteLabel(Number(v));
                    act(u, 'sportovec', athleteBody(v), t('Uživatel {jmeno} bude vidět data: {koho}. Pokračovat?', { jmeno: u.name, koho: what }));
                  }}
                >
                  {#each data.athletes as a (a)}<option value={String(a)}>{athleteLabel(a)}</option>{/each}
                  <option value="new">{t('nový sportovec')}</option>
                </select>
              </td>
              <td><span class={['st', { bad: !u.active || u.locked }]}>{stav(u)}</span></td>
              <td>{u.totp ? t('zapnutý') : '–'}</td>
              <td class="acts">
                {#if !u.me}
                  {#if u.active}
                    <button class="btn btn-sm btn-danger" disabled={busy} onclick={() => act(u, 'zablokovat', undefined, t('Zablokovat a odhlásit uživatele {jmeno}?', { jmeno: u.name }))}>{t('Zablokovat')}</button>
                  {:else}
                    <button class="btn btn-sm" disabled={busy} onclick={() => act(u, 'odblokovat')}>{t('Odblokovat')}</button>
                  {/if}
                {/if}
                <button class="btn btn-sm" disabled={busy} onclick={() => act(u, 'heslo', undefined, t('Vygenerovat nové heslo pro {jmeno}? Staré přestane platit.', { jmeno: u.name }))}>{t('Nové heslo')}</button>
                {#if u.totp}<button class="btn btn-sm" disabled={busy} onclick={() => act(u, '2fa-vypnout', undefined, t('Vypnout druhý faktor uživateli {jmeno}?', { jmeno: u.name }))}>{t('Vypnout 2FA')}</button>{/if}
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  </section>

  <section class="card">
    <h2>{t('Nový uživatel')}</h2>
    <form class="form-row" onsubmit={create}>
      <label class="f">{t('Jméno (malá písmena)')}<input class="input" bind:value={f.name} autocomplete="off" required /></label>
      <label class="f">{t('Role')}
        <select class="input" bind:value={f.role}>{#each data.roles as r (r.id)}<option value={r.id}>{ts(r.label)}</option>{/each}</select>
      </label>
      <label class="f">{t('Data sportovce')}
        <select class="input" bind:value={f.athlete}>
          {#each data.athletes as a (a)}<option value={String(a)}>{athleteLabel(a)}</option>{/each}
          <option value="new">{t('nový sportovec')}</option>
        </select>
      </label>
      <label class="f">{tn('Heslo (aspoň {n} znak)', 'Heslo (aspoň {n} znaků)', data.min_password)}<input class="input" type="password" autocomplete="new-password" minlength={data.min_password} bind:value={f.password} required /></label>
      <button class="btn btn-primary" disabled={busy}>{t('Vytvořit')}</button>
    </form>
  </section>
{/if}

<style>
  .who {
    display: inline-flex;
    align-items: center;
    gap: var(--sp-2);
  }
  h2 {
    font-size: var(--fs-base);
    margin: 0 0 12px;
  }
  section,
  .msgbox {
    margin-bottom: var(--gap);
  }
  .msgbox .notice {
    margin-top: 8px;
    color: var(--text);
  }
  .small {
    font-size: var(--fs-sm);
  }
  .sm {
    font-size: var(--fs-sm);
    padding: 5px 10px;
  }
  .acts {
    display: flex;
    gap: 6px;
    justify-content: flex-end;
    flex-wrap: wrap;
  }
  .st.bad {
    color: var(--bad);
  }
</style>
