<script lang="ts">
  import { Notice, PageHeader, Skeleton } from '../../lib/ui';
  import { get, post, type Me } from '../../lib/api';
  import Spoluprace from '../../components/Spoluprace.svelte';
  import AthleteProfile from '../../components/AthleteProfile.svelte';
  import AvatarUpload from '../../components/AvatarUpload.svelte';
  import InstallApp from '../../components/InstallApp.svelte';
  import { LANGS, applyUserLang, t, tn, ts } from '../../lib/i18n.svelte';

  let { me }: { me: Me } = $props();

  type Account = {
    name: string;
    role: string;
    role_label: string;
    totp: boolean;
    backup_left: number;
    pending: { secret: string; qr_svg: string } | null;
    min_password: number;
    lang: string | null;
    backup_codes?: string[];
  };

  let a = $state<Account | null>(null);
  let error = $state('');
  let codes = $state<string[]>([]);
  get<Account>('/api/v1/ucet').then((d) => (a = d), (e) => (error = e.message));

  let pw = $state({ old: '', new: '', new2: '' });
  let pwMsg = $state('');
  let busy = $state(false);
  async function changePassword(e: SubmitEvent) {
    e.preventDefault();
    pwMsg = '';
    if (pw.new !== pw.new2) {
      pwMsg = t('Nová hesla se neshodují.');
      return;
    }
    busy = true;
    try {
      await post('/api/v1/ucet/heslo', pw);
      // změna hesla odhlásí všechna zařízení
      location.href = '/login?next=' + encodeURIComponent('/app/ucet');
    } catch (err) {
      pwMsg = (err as Error).message;
    } finally {
      busy = false;
    }
  }

  let langMsg = $state('');
  async function changeLang(e: Event) {
    const lang = (e.currentTarget as HTMLSelectElement).value;
    langMsg = '';
    try {
      a = await post<Account>('/api/v1/ucet/jazyk', { lang });
      await applyUserLang(a.lang);
    } catch (err) {
      langMsg = (err as Error).message;
    }
  }

  let code = $state('');
  let offPassword = $state('');
  let faMsg = $state<{ text: string; ok: boolean } | null>(null);
  async function twofa(action: string, extra: Record<string, string> = {}, ok = '') {
    faMsg = null;
    busy = true;
    try {
      const r = await post<Account>('/api/v1/ucet/2fa', { action, ...extra });
      a = r;
      codes = r.backup_codes ?? [];
      code = '';
      offPassword = '';
      if (ok) faMsg = { text: ok, ok: true };
    } catch (err) {
      faMsg = { text: (err as Error).message, ok: false };
    } finally {
      busy = false;
    }
  }
</script>

<PageHeader title={t('Účet')} />
{#if error}
  <Notice tone="bad">{t('Účet nejde načíst: {chyba}', { chyba: error })}</Notice>
{:else if !a}
  <div aria-busy="true"><Skeleton height="300px" /></div>
{:else}
  <p class="muted lead">{t('Přihlášen jako')} <b>{a.name}</b> · {ts(a.role_label)}</p>

  <section class="card">
    <h2>{t('Profilová fotka')}</h2>
    <AvatarUpload {me} />
  </section>

  <AthleteProfile canEdit={me.can.profile} />

  <section class="card">
    <h2>{t('Jazyk')}</h2>
    <label class="f lang">
      {t('Jazyk rozhraní')}
      <select class="input" name="lang" value={a.lang ?? ''} onchange={changeLang}>
        <option value="">{t('Podle prohlížeče')}</option>
        {#each LANGS as l (l.code)}
          <option value={l.code}>{l.name}{l.complete ? '' : ` (${t('rozpracováno')})`}</option>
        {/each}
      </select>
    </label>
    {#if langMsg}<p class="msg-err small" role="alert">{langMsg}</p>{/if}
  </section>

  <InstallApp canTokens={me.can.tokens} />

  <section class="card">
    <h2>{t('Změna hesla')}</h2>
    <form class="stack" onsubmit={changePassword}>
      <label class="f">{t('Současné heslo')}<input class="input" type="password" autocomplete="current-password" bind:value={pw.old} required /></label>
      <label class="f">{tn('Nové heslo (aspoň {n} znak)', 'Nové heslo (aspoň {n} znaků)', a.min_password)}<input class="input" type="password" autocomplete="new-password" minlength={a.min_password} bind:value={pw.new} required /></label>
      <label class="f">{t('Nové heslo znovu')}<input class="input" type="password" autocomplete="new-password" bind:value={pw.new2} required /></label>
      <div><button class="btn btn-primary" disabled={busy}>{t('Změnit heslo')}</button></div>
    </form>
    {#if pwMsg}<p class="msg-err small" role="alert">{pwMsg}</p>{/if}
    <p class="muted small">{t('Po změně hesla se odhlásí všechna zařízení.')}</p>
  </section>

  <section class="card">
    <h2>{t('Druhý faktor (TOTP)')}</h2>
    {#if codes.length}
      <div class="notice">
        <p><b>{t('Záložní kódy.')}</b> {t('Ulož si je hned, ukazují se jen teď. Každý platí jednou, když nemáš telefon.')}</p>
        <ul class="codes">{#each codes as c (c)}<li><code>{c}</code></li>{/each}</ul>
      </div>
    {/if}
    {#if a.totp}
      <p><span class="msg-ok">{t('Zapnutý.')}</span> {tn('Zbývá {n} záložní kód.', 'Zbývají {n} záložní kódy.', a.backup_left)}</p>
      <form class="form-row" onsubmit={(e) => (e.preventDefault(), twofa('off', { password: offPassword }, t('Druhý faktor je vypnutý.')))}>
        <label class="f">{t('Heslo pro vypnutí')}<input class="input" type="password" autocomplete="current-password" bind:value={offPassword} required /></label>
        <button class="btn btn-danger" disabled={busy}>{t('Vypnout druhý faktor')}</button>
      </form>
    {:else if a.pending}
      <p>{t('Naskenuj QR kód v aplikaci (Aegis, Google Authenticator, 1Password, Bitwarden…) a opiš kód, který ukáže.')}</p>
      <div class="qr">{@html a.pending.qr_svg}</div>
      <p class="muted small">{t('Ruční zadání:')} <code class="secret">{a.pending.secret}</code></p>
      <form class="form-row" onsubmit={(e) => (e.preventDefault(), twofa('confirm', { code }, t('Druhý faktor je zapnutý.')))}>
        <label class="f">{t('Kód z aplikace')}<input class="input code" autocomplete="one-time-code" inputmode="numeric" bind:value={code} required /></label>
        <button class="btn btn-primary" disabled={busy}>{t('Zapnout')}</button>
        <button type="button" class="btn" disabled={busy} onclick={() => twofa('cancel')}>{t('Zrušit')}</button>
      </form>
    {:else}
      <p class="muted">{t('Vypnutý. Po zapnutí bude přihlášení chtít i kód z aplikace v telefonu.')}</p>
      <button class="btn btn-primary" disabled={busy} onclick={() => twofa('start')}>{t('Zapnout druhý faktor')}</button>
    {/if}
    {#if faMsg}<p class={['small', faMsg.ok ? 'msg-ok' : 'msg-err']} role="status">{faMsg.text}</p>{/if}
  </section>
{/if}

<Spoluprace />

<style>
  .lead {
    margin: 0 0 20px;
  }
  h2 {
    font-size: var(--fs-base);
    margin: 0 0 12px;
  }
  section {
    margin-bottom: var(--gap);
  }
  .lang {
    max-width: 360px;
  }
  .stack {
    display: grid;
    gap: 12px;
    max-width: 360px;
  }
  .small {
    font-size: var(--fs-sm);
  }
  .qr {
    width: 200px;
    padding: 10px;
    background: #fff;
    border-radius: var(--radius-sm);
    margin: 8px 0;
  }
  .qr :global(svg) {
    display: block;
    width: 100%;
    height: auto;
  }
  .secret {
    user-select: all;
    word-break: break-all;
  }
  .code {
    width: 140px;
    letter-spacing: 0.15em;
  }
  .codes {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(130px, 1fr));
    gap: 6px;
    list-style: none;
    padding: 0;
    margin: 8px 0 0;
  }
  .notice p {
    margin: 0;
  }
  .notice {
    margin-bottom: 12px;
  }
</style>
