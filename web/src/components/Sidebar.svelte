<script lang="ts">
  // Menu (#194): přepínač sportovce, hlavní menu, rozbalovací Analýza, Nastavení a nabídka účtu.
  import type { Me, NavItem } from '../lib/api';
  import { get, logout, post } from '../lib/api';
  import { link, route } from '../lib/router.svelte';
  import { isActive } from '../lib/nav.svelte';
  import { theme, setMode } from '../lib/theme.svelte';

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

  const modes = [
    { id: 'system', label: 'Podle systému' },
    { id: 'light', label: 'Světlý' },
    { id: 'dark', label: 'Tmavý' },
  ] as const;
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
    <span class="num">runlab</span>
  </a>
  <button class="menu-btn" aria-expanded={open} aria-controls="hlavni-menu" aria-label="Menu" onclick={() => (open = !open)}>
    <svg width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"
      ><path d="M4 7h16M4 12h16M4 17h16"></path></svg
    >
  </button>
</header>

<nav id="hlavni-menu" class={{ open }} aria-label="Hlavní menu">
  {#if sw && sw.athletes.length > 1}
    <label class="athlete">
      <span class="label">Sportovec</span>
      <select value={String(sw.current)} onchange={pick} aria-label="Zobrazený sportovec">
        {#each sw.athletes as a (a.id)}<option value={String(a.id)}>{a.label}</option>{/each}
      </select>
    </label>
  {:else if sw && currentLabel}
    <div class="athlete"><span class="label">Sportovec</span><b class="small">{currentLabel}</b></div>
  {/if}

  <div class="group">
    {#each main as item (item.href)}
      <a href={item.href} onclick={item.legacy ? undefined : go} aria-current={active(item) ? 'page' : undefined}>{item.label}</a>
    {/each}
  </div>

  {#if analysis.length}
    <div class="group">
      <button class="grp" aria-expanded={analysisOpen || analysisActive} aria-controls="menu-analyza" onclick={toggleAnalysis}>
        <span class="label">Analýza</span>
        <svg class="chev" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m9 6 6 6-6 6"></path></svg>
      </button>
      {#if analysisOpen || analysisActive}
        <div id="menu-analyza" class="group">
          {#each analysis as item (item.href)}
            <a href={item.href} onclick={item.legacy ? undefined : go} aria-current={active(item) ? 'page' : undefined}>{item.label}</a>
          {/each}
        </div>
      {/if}
    </div>
  {/if}

  <div class="foot">
    {#if settings.length}
      <a href={settings[0].href} onclick={go} aria-current={settingsActive && !isActive('/app/ucet') ? 'page' : undefined}>
        <span>Nastavení</span>
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="3"></circle><path d="M19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.8-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.8 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.8.3H9a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.8V9a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z"></path></svg>
      </a>
    {/if}
    <details class="usermenu" bind:this={userMenu}>
      <summary aria-label="Nabídka účtu">
        <span class="avatar" aria-hidden="true">{me.name.slice(0, 1).toUpperCase()}</span>
        <span class="who"><b>{me.name}</b><span class="muted">{me.role}</span></span>
        <svg class="chev up" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m6 15 6-6 6 6"></path></svg>
      </summary>
      <div class="pop">
        <a href="/app/ucet" onclick={go} aria-current={isActive('/app/ucet') ? 'page' : undefined}>Účet a spolupráce</a>
        <label class="theme">
          <span>Vzhled</span>
          <select value={theme.mode} onchange={(e) => setMode((e.currentTarget as HTMLSelectElement).value as 'system' | 'light' | 'dark')}>
            {#each modes as m (m.id)}<option value={m.id}>{m.label}</option>{/each}
          </select>
        </label>
        <button class="btn" onclick={logout}>Odhlásit</button>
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
    font-size: 20px;
    font-weight: 700;
    letter-spacing: -0.02em;
    min-height: 44px;
  }
  .menu-btn {
    display: none;
    width: 44px;
    height: 44px;
    border: 1px solid var(--line);
    border-radius: 12px;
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
    justify-content: space-between;
    gap: 10px;
    padding: 6px 12px;
    border-radius: var(--radius-sm);
    color: var(--text-2);
    text-decoration: none;
    font-size: 14px;
    font-weight: 500;
  }
  nav a:hover {
    background: var(--line-soft);
    color: var(--text);
  }
  nav a[aria-current='page'] {
    background: var(--accent-soft);
    color: var(--accent-strong);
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
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 0 12px 10px;
    border-bottom: 1px solid var(--line);
  }
  .small {
    font-size: 14px;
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
    transition: transform 0.15s;
  }
  .grp[aria-expanded='true'] .chev {
    transform: rotate(90deg);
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
    font-weight: 700;
    font-size: 14px;
  }
  .pop {
    position: absolute;
    bottom: calc(100% + 6px);
    left: 0;
    right: 0;
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: 12px;
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.12);
    padding: 8px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    z-index: 20;
  }
  .pop .theme {
    padding: 0 12px;
    font-size: 14px;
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
    font-size: 13px;
    color: var(--text);
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: 8px;
    padding: 6px 8px;
    min-height: 36px;
  }
  .who {
    display: flex;
    flex-direction: column;
    font-size: 14px;
    line-height: 1.3;
    min-width: 0;
  }
  .who .muted {
    font-size: 12px;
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
