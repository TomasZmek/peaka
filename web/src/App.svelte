<script lang="ts">
  import { loadMe, get, type Me, type NavItem } from './lib/api';
  import { applyUserLang, locale, t } from './lib/i18n.svelte';
  import { route, match, navigate } from './lib/router.svelte';
  import { navState, appPath } from './lib/nav.svelte';
  import Sidebar from './components/Sidebar.svelte';
  import BottomNav from './components/BottomNav.svelte';
  import { offline, checkUser } from './lib/offline.svelte';
  import { dayShort } from './lib/format';
  import Icon from './components/Icon.svelte';
  import Prehled from './routes/Prehled.svelte';
  import NotFound from './routes/NotFound.svelte';
  import Aktivity from './routes/Aktivity.svelte';
  import NovaAktivita from './routes/NovaAktivita.svelte';
  import Aktivita from './routes/Aktivita.svelte';
  import Kalendar from './routes/Kalendar.svelte';
  import Zavody from './routes/Zavody.svelte';
  import ZavodDetail from './routes/ZavodDetail.svelte';
  import Zony from './routes/Zony.svelte';
  import Moduly from './routes/sprava/Moduly.svelte';
  import Joby from './routes/sprava/Joby.svelte';
  import Ucet from './routes/sprava/Ucet.svelte';
  import Uzivatele from './routes/sprava/Uzivatele.svelte';
  import Tokeny from './routes/sprava/Tokeny.svelte';
  import Audit from './routes/sprava/Audit.svelte';
  import Vzhled from './routes/sprava/Vzhled.svelte';
  import Regenerace from './routes/m/Regenerace.svelte';
  import Energie from './routes/m/Energie.svelte';
  import Jidlo from './routes/Jidlo.svelte';
  import Hotovky from './routes/Hotovky.svelte';
  import Vykonnost from './routes/m/Vykonnost.svelte';
  import Priprava from './routes/m/Priprava.svelte';
  import Naklady from './routes/m/Naklady.svelte';
  import Tabulka from './routes/m/Tabulka.svelte';
  import Telo from './routes/m/Telo.svelte';
  import ImportSouboru from './routes/m/ImportSouboru.svelte';
  import NutriDatabaze from './routes/m/NutriDatabaze.svelte';
  import PlanAi from './routes/m/PlanAi.svelte';
  import AiRozbor from './routes/m/AiRozbor.svelte';
  import type { Component } from 'svelte';

  // reaktivní: změna fotky v Účtu se hned ukáže i v menu (#246)
  let me = $state<Me>() as Me;
  const ready = Promise.all([loadMe(), get<NavItem[]>('/api/v1/nav')]).then(async ([m, nav]) => {
    me = m;
    navState.items = nav;
    // data pro offline patří jen tomuto uživateli a sportovci (#256)
    checkUser(`${m.name}|${m.athlete}`);
    await applyUserLang(me.lang);
    return nav;
  });

  // /nastaveni = první karta Nastavení, na kterou má uživatel oprávnění (#194)
  $effect(() => {
    if (route.path.replace(/\/$/, '') === '/nastaveni' && navState.items.length) {
      const first = navState.items.find((i) => i.group === 'nastaveni');
      navigate(first ? appPath(first.href) : '/ucet', { replace: true });
    }
  });

  const pages: [string, Component<any>][] = [
    ['/', Prehled],
    ['/aktivity', Aktivity],
    ['/aktivity/nova', NovaAktivita],
    ['/aktivity/:id', Aktivita],
    ['/kalendar', Kalendar],
    ['/zavody', Zavody],
    ['/zavody/:id', ZavodDetail],
    ['/jidlo', Jidlo],
    ['/jidlo/hotovky', Hotovky],
    ['/jidlo/hotovky/:id', Hotovky],
    ['/zony', Zony],
    ['/moduly', Moduly],
    ['/joby', Joby],
    ['/ucet', Ucet],
    ['/uzivatele', Uzivatele],
    ['/tokeny', Tokeny],
    ['/audit', Audit],
    ['/vzhled', Vzhled],
    ['/m/readiness', Regenerace],
    ['/m/energy', Energie],
    ['/m/progress', Vykonnost],
    ['/m/race-prep', Priprava],
    ['/m/costs', Naklady],
    ['/m/sheet', Tabulka],
    ['/m/body', Telo],
    ['/m/fit-import', ImportSouboru],
    ['/m/nutridatabaze', NutriDatabaze],
    ['/m/plan-ai', PlanAi],
    ['/m/ai-analysis', AiRozbor],
  ];
  // stažení dolů pro obnovení (#256): v nainstalované aplikaci na iOS chybí obnovení prohlížeče
  let refresh = $state(0);
  let pull = $state(0);
  let pullStart = -1;
  const standalone = matchMedia('(display-mode: standalone)').matches || (navigator as { standalone?: boolean }).standalone === true;
  function touchStart(e: TouchEvent) {
    pullStart = standalone && scrollY <= 0 && e.touches.length === 1 ? e.touches[0].clientY : -1;
  }
  function touchMove(e: TouchEvent) {
    if (pullStart < 0) return;
    const dy = e.touches[0].clientY - pullStart;
    pull = dy > 0 ? Math.min(dy * 0.5, 90) : 0;
  }
  function touchEnd() {
    if (pull >= 64) refresh++;
    pull = 0;
    pullStart = -1;
  }
  const savedAt = $derived.by(() => {
    if (!offline.saved) return '';
    const d = new Date(offline.saved);
    const day = d.toLocaleDateString('sv-SE'); // YYYY-MM-DD v místním čase
    return `${dayShort(day)} ${d.toLocaleTimeString(locale(), { hour: '2-digit', minute: '2-digit' })}`;
  });

  const current = $derived.by((): { page: Component<any>; params: Record<string, string> } => {
    for (const [pattern, page] of pages) {
      const params = match(pattern, route.path);
      if (params) return { page, params };
    }
    return { page: NotFound, params: {} };
  });
</script>

{#await ready}
  <div class="loading" aria-busy="true">{t('Načítám…')}</div>
{:then nav}
  <div class="shell">
    <aside><Sidebar {me} {nav} /></aside>
    <main ontouchstart={touchStart} ontouchmove={touchMove} ontouchend={touchEnd} ontouchcancel={touchEnd}>
      {#if pull > 0}
        <div class="pull" style:height="{pull}px" aria-hidden="true"><span class={{ ready: pull >= 64 }}><Icon name="refresh-cw" size={18} /></span></div>
      {/if}
      {#if offline.saved || !offline.online}
        <div class="offline" role="status">
          <Icon name="wifi-off" size={16} />
          {offline.saved ? t('Bez spojení: data z {cas}', { cas: savedAt }) : t('Bez spojení: změny se neuloží')}
        </div>
      {/if}
      {#key current.page}
        {#key refresh}
          <current.page {me} params={current.params} />
        {/key}
      {/key}
    </main>
    <BottomNav {me} {nav} />
  </div>
{:catch e}
  <div class="loading" role="alert">{t('Aplikaci se nepodařilo načíst: {chyba}', { chyba: e.message })}</div>
{/await}

<style>
  .shell {
    display: flex;
    min-height: 100vh;
  }
  aside {
    flex: 0 0 248px;
    background: var(--surface);
    border-right: 1px solid var(--line);
    padding: 16px 16px 12px;
    display: flex;
    flex-direction: column;
    position: sticky;
    top: 0;
    height: 100vh;
    overflow-y: auto;
  }
  main {
    flex: 1;
    min-width: 0;
    padding: 28px clamp(16px, 3vw, 40px) 48px;
    max-width: var(--content-max);
  }
  .pull {
    display: flex;
    align-items: flex-end;
    justify-content: center;
    overflow: hidden;
    color: var(--muted);
  }
  .pull span {
    padding-bottom: var(--sp-2);
    transition: transform 0.15s;
  }
  .pull .ready {
    color: var(--accent);
    transform: rotate(180deg);
  }
  .offline {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    margin: 0 0 var(--sp-4);
    padding: var(--sp-2) var(--sp-3);
    border-radius: var(--r-sm);
    background: var(--warn-soft, #fef3c7);
    color: var(--text);
    font-size: var(--fs-sm);
  }
  .loading {
    padding: 48px;
    color: var(--muted);
  }
  @media (max-width: 860px) {
    .shell {
      flex-direction: column;
    }
    aside {
      position: sticky;
      z-index: 30;
      height: auto;
      flex: none;
      padding: calc(6px + env(safe-area-inset-top, 0px)) max(16px, env(safe-area-inset-right, 0px)) 6px max(16px, env(safe-area-inset-left, 0px));
      border-right: 0;
      border-bottom: 1px solid var(--line);
    }
    /* místo pro spodní lištu a domovskou lištu iPhonu (#256) */
    main {
      padding: 20px max(16px, env(safe-area-inset-right, 0px)) calc(88px + env(safe-area-inset-bottom, 0px)) max(16px, env(safe-area-inset-left, 0px));
    }
  }
</style>
