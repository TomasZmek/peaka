<script lang="ts">
  import Avatar from './Avatar.svelte';
  // Menu (#194): přepínač sportovce, hlavní menu, rozbalovací Analýza, Nastavení a nabídka účtu; ikony (#199).
  import type { Me, NavItem } from '../lib/api';
  import { get, logout, post } from '../lib/api';
  import { link, route } from '../lib/router.svelte';
  import { isActive } from '../lib/nav.svelte';
  import { theme, setMode } from '../lib/theme.svelte';
  import Icon from './Icon.svelte';
  import { t, ts } from '../lib/i18n.svelte';

  let { me, nav }: { me: Me; nav: NavItem[] } = $props();
  let open = $state(false);

  const main = $derived(nav.filter((i) => i.group === 'hlavni'));
  const analysis = $derived(nav.filter((i) => i.group === 'analyza'));
  const settings = $derived(nav.filter((i) => i.group === 'nastaveni'));
  const pageItems = $derived(nav.filter((i) => i.group === 'stranka'));

  /** Položka je aktivní i na stránce, která k ní patří (Import souboru → Aktivity). */
  function active(item: NavItem) {
    if (item.legacy) return false;
    return isActive(item.href) || pageItems.some((c) => c.parent === item.href && isActive(c.href));
  }
  const settingsActive = $derived(settings.some((i) => isActive(i.href)) || isActive('/app/ucet'));
  const analysisActive = $derived(analysis.some((i) => active(i)));

  const KEY = 'runlab.menu.analyza';
  let analysisOpen = $state(localStorage.getItem(KEY) !== 'zavreno');
  function toggleAnalysis() {
    analysisOpen = !analysisOpen;
    localStorage.setItem(KEY, analysisOpen ? 'otevreno' : 'zavreno');
  }

  // trenér přepíná mezi sportovci, se kterými spolupracuje (#189)
  type Switch = { athletes: { id: number; label: string }[]; current: number };
  let sw = $state<Switch | null>(null);
  $effect(() => {
    if (me.role === 'trenér') get<Switch>('/api/v1/ucet/spoluprace').then((d) => (sw = d), () => {});
  });
  const currentLabel = $derived(sw?.athletes.find((a) => a.id === sw?.current)?.label ?? '');
  async function pick(e: Event) {
    const athlete = Number((e.currentTarget as HTMLSelectElement).value);
    try {
      await post('/api/v1/ucet/sportovec', { athlete });
      location.reload();
    } catch (err) {
      alert((err as Error).message);
    }
  }

  let userMenu = $state<HTMLDetailsElement>();
  function go(e: MouseEvent) {
    open = false;
    if (userMenu) userMenu.open = false;
    link(e);
  }

  const modes = $derived([
    { id: 'system', label: t('Podle systému') },
    { id: 'light', label: t('Světlý') },
    { id: 'dark', label: t('Tmavý') },
  ] as const);
  // na menší obrazovce se menu po přechodu zavře
  $effect(() => {
    void route.path;
    open = false;
  });
</script>

<header class="bar">
  <a class="brand" href="/app/" onclick={go}>
    <svg width="28" height="28" viewBox="0 0 28 28" aria-hidden="true"
      ><rect width="28" height="28" rx="8" fill="var(--accent)"></rect><path
        d="M7 19c3-8 6-10 7-10s2 6 7-1"
        stroke="#fff"
        stroke-width="2.4"
        fill="none"
        stroke-linecap="round"
      ></path></svg
    >
    <span class="num">Peaka</span>
  </a>
  <button class="menu-btn" aria-expanded={open} aria-controls="hlavni-menu" aria-label={t('Menu')} onclick={() => (open = !open)}>
    <svg width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"
      ><path d="M4 7h16M4 12h16M4 17h16"></path></svg
    >
  </button>
</header>

<nav id="hlavni-menu" class={{ open }} aria-label={t('Hlavní menu')}>
  {#if sw && currentLabel}
    <label class={["athlete", { multi: sw.athletes.length > 1 }]}>
      <span class="avatar sm" aria-hidden="true">{currentLabel.slice(0, 1).toUpperCase()}</span>
      <span class="who"><small>{t('Sportovec')}</small><b>{currentLabel}</b></span>
      {#if sw.athletes.length > 1}
        <Icon name="chevrons-up-down" size={16} />
        <select value={String(sw.current)} onchange={pick} aria-label={t('Zobrazený sportovec')}>
          {#each sw.athletes as a (a.id)}<option value={String(a.id)}>{a.label}</option>{/each}
        </select>
      {/if}
    </label>
  {/if}

  <div class="group">
    {#each main as item (item.href)}
      <a href={item.href} onclick={item.legacy ? undefined : go} aria-current={active(item) ? 'page' : undefined}><Icon name={item.icon} /><span>{ts(item.label)}</span></a>
    {/each}
  </div>

  {#if analysis.length}
    <div class="group">
      <button class="grp" aria-expanded={analysisOpen || analysisActive} aria-controls="menu-analyza" onclick={toggleAnalysis}>
        <span class="label">{t('Analýza')}</span>
        <span class="chev"><Icon name="chevron-down" size={16} /></span>
      </button>
      {#if analysisOpen || analysisActive}
        <div id="menu-analyza" class="group">
          {#each analysis as item (item.href)}
            <a href={item.href} onclick={item.legacy ? undefined : go} aria-current={active(item) ? 'page' : undefined}><Icon name={item.icon} /><span>{ts(item.label)}</span></a>
          {/each}
        </div>
      {/if}
    </div>
  {/if}

  <div class="foot">
    {#if settings.length}
      <a href={settings[0].href} onclick={go} aria-current={settingsActive && !isActive('/app/ucet') ? 'page' : undefined}>
        <Icon name="settings" /><span>{t('Nastavení')}</span>
      </a>
    {/if}
    <details class="usermenu" bind:this={userMenu}>
      <summary aria-label={t('Nabídka účtu')}>
        <Avatar name={me.name} src={me.avatar} />
        <span class="who"><b>{me.name}</b><span class="muted">{ts(me.role)}</span></span>
        <span class="chev up"><Icon name="chevron-up" size={16} /></span>
      </summary>
      <div class="pop">
        <a href="/app/ucet" onclick={go} aria-current={isActive('/app/ucet') ? 'page' : undefined}>{t('Účet a spolupráce')}</a>
        <label class="theme">
          <span>{t('Vzhled')}</span>
          <select value={theme.mode} onchange={(e) => setMode((e.currentTarget as HTMLSelectElement).value as 'system' | 'light' | 'dark')}>
            {#each modes as m (m.id)}<option value={m.id}>{m.label}</option>{/each}
          </select>
        </label>
        <button class="btn" onclick={logout}>{t('Odhlásit')}</button>
        <a class="version" href={`https://github.com/TomasZmek/peaka/releases/tag/v${me.version}`} target="_blank" rel="noopener noreferrer" title={t('Poznámky k vydání')}>
          Peaka v{me.version}
        </a>
      </div>
    </details>
  </div>
</nav>

<style>
  .bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 0 8px;
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 10px;
    text-decoration: none;
    color: var(--text);
    font-size: var(--fs-xl);
    font-weight: var(--fw-bold);
    letter-spacing: -0.02em;
    min-height: 44px;
  }
  .menu-btn {
    display: none;
    width: 44px;
    height: 44px;
    border: 1px solid var(--line);
    border-radius: var(--r-md);
    background: var(--surface);
    color: var(--text);
    cursor: pointer;
    align-items: center;
    justify-content: center;
  }
  nav {
    display: flex;
    flex-direction: column;
    gap: 12px;
    flex: 1;
    padding-top: 14px;
  }
  .group {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .group .label {
    padding: 0 12px 4px;
  }
  nav a {
    display: flex;
    align-items: center;
    gap: 11px;
    padding: 7px 12px;
    border-radius: var(--radius-sm);
    color: var(--text-2);
    text-decoration: none;
    font-size: var(--fs-md);
    font-weight: var(--fw-medium);
  }
  nav a:hover {
    background: var(--line-soft);
    color: var(--text);
  }
  nav a :global(.icon) {
    color: var(--muted);
  }
  nav a:hover :global(.icon) {
    color: var(--text-2);
  }
  nav a[aria-current='page'] {
    background: var(--accent-soft);
    color: var(--accent-strong);
    box-shadow: inset 3px 0 0 var(--accent);
  }
  nav a[aria-current='page'] :global(.icon) {
    color: var(--accent);
  }
  .foot {
    margin-top: auto;
    border-top: 1px solid var(--line);
    padding-top: 10px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .athlete {
    position: relative;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 10px;
    border: 1px solid var(--line);
    border-radius: var(--r-md);
    color: var(--muted);
  }
  .athlete.multi:hover {
    background: var(--line-soft);
  }
  .athlete .who {
    flex: 1;
    color: var(--text);
  }
  .athlete small {
    font-size: var(--fs-2xs);
    color: var(--muted);
  }
  /* neviditelný select přes celou kartičku: nativní výběr i na mobilu */
  .athlete select {
    position: absolute;
    inset: 0;
    opacity: 0;
    cursor: pointer;
    width: 100%;
    height: 100%;
  }
  .grp {
    display: flex;
    align-items: center;
    justify-content: space-between;
    width: 100%;
    background: none;
    border: 0;
    padding: 4px 12px;
    cursor: pointer;
    color: var(--muted);
    border-radius: var(--radius-sm);
  }
  .grp:hover {
    background: var(--line-soft);
  }
  .grp .label {
    padding: 0;
  }
  .chev {
    display: inline-flex;
    transition: transform 0.15s;
  }
  .grp[aria-expanded='false'] .chev {
    transform: rotate(-90deg);
  }
  .usermenu {
    position: relative;
  }
  .usermenu summary {
    list-style: none;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 6px 12px;
    border-radius: var(--radius-sm);
    cursor: pointer;
  }
  .usermenu summary::-webkit-details-marker {
    display: none;
  }
  .usermenu summary:hover {
    background: var(--line-soft);
  }
  .usermenu summary .chev {
    margin-left: auto;
    color: var(--muted);
  }
  .usermenu[open] summary .chev {
    transform: rotate(180deg);
  }
  .avatar {
    flex: none;
    width: 30px;
    height: 30px;
    border-radius: 50%;
    background: var(--accent-soft);
    color: var(--accent-strong);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    font-weight: var(--fw-bold);
    font-size: var(--fs-md);
  }
  .avatar.sm {
    width: 26px;
    height: 26px;
    font-size: var(--fs-sm);
  }
  .pop {
    position: absolute;
    bottom: calc(100% + 6px);
    left: 0;
    right: 0;
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--r-md);
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.12);
    padding: 8px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    z-index: 20;
  }
  .pop .version {
    padding: 2px 12px 0;
    font-size: var(--fs-sm);
    color: var(--text-2);
  }
  .pop .version:hover {
    color: var(--text);
  }
  .pop .theme {
    padding: 0 12px;
    font-size: var(--fs-md);
    color: var(--text-2);
  }
  .pop .btn {
    margin: 2px 4px 0;
  }
  .theme {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 0 12px;
  }
  select {
    font: inherit;
    font-size: var(--fs-sm);
    color: var(--text);
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--r-sm);
    padding: 6px 8px;
    min-height: 36px;
  }
  .who {
    display: flex;
    flex-direction: column;
    font-size: var(--fs-md);
    line-height: 1.3;
    min-width: 0;
  }
  .who .muted {
    font-size: var(--fs-xs);
  }

  @media (max-width: 860px) {
    .menu-btn {
      display: inline-flex;
    }
    nav {
      display: none;
      padding-top: 16px;
    }
    nav.open {
      display: flex;
    }
  }
</style>
