<script lang="ts">
  // Spodní lišta na telefonu (#256): Přehled, Kalendář, Aktivity, Analýza a Víc na dosah palce.
  // Analýza a Víc otevřou spodní list; postranní menu zůstává jen na širší obrazovce.
  import type { Me, NavItem } from '../lib/api';
  import { get, logout, post } from '../lib/api';
  import { link, route } from '../lib/router.svelte';
  import { isActive } from '../lib/nav.svelte';
  import { theme, setMode } from '../lib/theme.svelte';
  import { t, ts } from '../lib/i18n.svelte';
  import { Sheet, Segmented } from '../lib/ui';
  import Icon from './Icon.svelte';
  import Avatar from './Avatar.svelte';

  let { me, nav }: { me: Me; nav: NavItem[] } = $props();

  const TABS = ['/app/', '/app/kalendar', '/app/aktivity'];
  const main = $derived(nav.filter((i) => i.group === 'hlavni'));
  const tabs = $derived(TABS.map((h) => main.find((i) => i.href === h)).filter((i): i is NavItem => !!i));
  const rest = $derived(main.filter((i) => !TABS.includes(i.href)));
  const analysis = $derived(nav.filter((i) => i.group === 'analyza'));
  const settings = $derived(nav.filter((i) => i.group === 'nastaveni'));
  const pageItems = $derived(nav.filter((i) => i.group === 'stranka'));

  const active = (item: NavItem) => !item.legacy && (isActive(item.href) || pageItems.some((c) => c.parent === item.href && isActive(c.href)));
  const analysisActive = $derived(analysis.some(active));
  const moreActive = $derived(rest.some(active) || settings.some((i) => isActive(i.href)) || isActive('/app/ucet'));

  let sheet = $state<'' | 'analyza' | 'vic'>('');
  $effect(() => {
    void route.path;
    sheet = '';
  });

  // trenér přepíná mezi sportovci (#189), stejně jako v postranním menu
  type Switch = { athletes: { id: number; label: string }[]; current: number };
  let sw = $state<Switch | null>(null);
  $effect(() => {
    if (me.role === 'trenér') get<Switch>('/api/v1/ucet/spoluprace').then((d) => (sw = d), () => {});
  });
  async function pick(e: Event) {
    try {
      await post('/api/v1/ucet/sportovec', { athlete: Number((e.currentTarget as HTMLSelectElement).value) });
      location.reload();
    } catch (err) {
      alert((err as Error).message);
    }
  }

  const modes = $derived([
    { value: 'system' as const, label: t('Systém'), icon: 'monitor' },
    { value: 'light' as const, label: t('Světlý'), icon: 'sun' },
    { value: 'dark' as const, label: t('Tmavý'), icon: 'moon' },
  ]);
</script>

<nav class="tabbar" aria-label={t('Hlavní menu')}>
  {#each tabs as item (item.href)}
    <a href={item.href} onclick={link} aria-current={active(item) ? 'page' : undefined}><Icon name={item.icon} size={22} /><span>{ts(item.label)}</span></a>
  {/each}
  {#if analysis.length}
    <button class={{ on: analysisActive }} aria-haspopup="dialog" aria-expanded={sheet === 'analyza'} onclick={() => (sheet = 'analyza')}>
      <Icon name="chart-column" size={22} /><span>{t('Analýza')}</span>
    </button>
  {/if}
  <button class={{ on: moreActive }} aria-haspopup="dialog" aria-expanded={sheet === 'vic'} onclick={() => (sheet = 'vic')}>
    <Icon name="ellipsis" size={22} /><span>{t('Víc')}</span>
  </button>
</nav>

<Sheet open={sheet === 'analyza'} title={t('Analýza')} onclose={() => (sheet = '')}>
  <div class="list">
    {#each analysis as item (item.href)}
      <a href={item.href} onclick={item.legacy ? undefined : link} aria-current={active(item) ? 'page' : undefined}><Icon name={item.icon} /><span>{ts(item.label)}</span><Icon name="chevron-right" size={16} /></a>
    {/each}
  </div>
</Sheet>

<Sheet open={sheet === 'vic'} title={t('Víc')} onclose={() => (sheet = '')}>
  <div class="list">
    <a class="me" href="/app/ucet" onclick={link} aria-current={isActive('/app/ucet') ? 'page' : undefined}>
      <Avatar name={me.name} src={me.avatar} />
      <span class="who"><b>{me.name}</b><small>{t('Účet a spolupráce')}</small></span>
      <Icon name="chevron-right" size={16} />
    </a>
    {#if sw && sw.athletes.length > 1}
      <label class="row">
        <span>{t('Zobrazený sportovec')}</span>
        <select value={String(sw.current)} onchange={pick}>
          {#each sw.athletes as a (a.id)}<option value={String(a.id)}>{a.label}</option>{/each}
        </select>
      </label>
    {/if}
    {#each rest as item (item.href)}
      <a href={item.href} onclick={item.legacy ? undefined : link} aria-current={active(item) ? 'page' : undefined}><Icon name={item.icon} /><span>{ts(item.label)}</span><Icon name="chevron-right" size={16} /></a>
    {/each}
    {#if settings.length}
      <a href={settings[0].href} onclick={link}><Icon name="settings" /><span>{t('Nastavení')}</span><Icon name="chevron-right" size={16} /></a>
    {/if}
    <div class="row">
      <span>{t('Vzhled')}</span>
      <Segmented label={t('Vzhled')} options={modes} value={theme.mode} onchange={(v) => setMode(v)} />
    </div>
    <button class="out" onclick={logout}><Icon name="log-out" /><span>{t('Odhlásit')}</span></button>
    <a class="version" href={`https://github.com/TomasZmek/peaka/releases/tag/v${me.version}`} target="_blank" rel="noopener noreferrer">Peaka v{me.version}</a>
  </div>
</Sheet>

<style>
  .tabbar {
    display: none;
  }
  @media (max-width: 860px) {
    .tabbar {
      position: fixed;
      left: 0;
      right: 0;
      bottom: 0;
      z-index: 40;
      display: flex;
      justify-content: space-around;
      background: color-mix(in srgb, var(--surface) 92%, transparent);
      backdrop-filter: blur(12px);
      -webkit-backdrop-filter: blur(12px);
      border-top: 1px solid var(--line);
      padding: 0 max(var(--sp-1), env(safe-area-inset-right, 0px)) env(safe-area-inset-bottom, 0px) max(var(--sp-1), env(safe-area-inset-left, 0px));
    }
  }
  .tabbar a,
  .tabbar button {
    flex: 1;
    min-width: 0;
    min-height: 56px;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 2px;
    padding: 6px 2px;
    border: 0;
    background: none;
    color: var(--muted);
    font: inherit;
    font-size: var(--fs-2xs);
    font-weight: var(--fw-medium);
    text-decoration: none;
    cursor: pointer;
    -webkit-tap-highlight-color: transparent;
  }
  .tabbar span {
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .tabbar [aria-current='page'],
  .tabbar .on {
    color: var(--accent);
  }
  .list {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .list a,
  .list .out {
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    min-height: 48px;
    padding: 0 var(--sp-3);
    border: 0;
    border-radius: var(--r-md);
    background: none;
    color: var(--text);
    font: inherit;
    font-size: var(--fs-md);
    text-decoration: none;
    text-align: left;
    cursor: pointer;
  }
  .list a > span,
  .list .out > span {
    flex: 1;
  }
  .list a :global(.icon) {
    color: var(--muted);
  }
  .list a:hover,
  .list .out:hover {
    background: var(--line-soft);
  }
  .list a[aria-current='page'] {
    background: var(--accent-soft);
    color: var(--accent-strong);
  }
  .me {
    margin-bottom: var(--sp-2);
    border: 1px solid var(--line) !important;
    min-height: 60px !important;
  }
  .who {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-width: 0;
  }
  .who small {
    color: var(--muted);
    font-size: var(--fs-xs);
  }
  .row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--sp-3);
    min-height: 52px;
    padding: 0 var(--sp-3);
    color: var(--text-2);
    font-size: var(--fs-md);
  }
  select {
    font: inherit;
    min-height: 44px;
    max-width: 55%;
    color: var(--text);
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--r-sm);
    padding: 0 var(--sp-2);
  }
  .out {
    color: var(--bad, #dc2626) !important;
  }
  .version {
    justify-content: center;
    min-height: 40px !important;
    color: var(--muted) !important;
    font-size: var(--fs-sm) !important;
  }
</style>
