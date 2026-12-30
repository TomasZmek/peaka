<script lang="ts">
  import { loadMe, get, type Me, type NavItem } from './lib/api';
  import { applyUserLang, t } from './lib/i18n.svelte';
  import { route, match, navigate } from './lib/router.svelte';
  import { navState, appPath } from './lib/nav.svelte';
  import Sidebar from './components/Sidebar.svelte';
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
  import Vykonnost from './routes/m/Vykonnost.svelte';
  import Priprava from './routes/m/Priprava.svelte';
  import Naklady from './routes/m/Naklady.svelte';
  import Tabulka from './routes/m/Tabulka.svelte';
  import Telo from './routes/m/Telo.svelte';
  import ImportSouboru from './routes/m/ImportSouboru.svelte';
  import PlanAi from './routes/m/PlanAi.svelte';
  import AiRozbor from './routes/m/AiRozbor.svelte';
  import type { Component } from 'svelte';

  // reaktivní: změna fotky v Účtu se hned ukáže i v menu (#246)
  let me = $state<Me>() as Me;
  const ready = Promise.all([loadMe(), get<NavItem[]>('/api/v1/nav')]).then(async ([m, nav]) => {
    me = m;
    navState.items = nav;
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
    ['/zony', Zony],
    ['/moduly', Moduly],
    ['/joby', Joby],
    ['/ucet', Ucet],
    ['/uzivatele', Uzivatele],
    ['/tokeny', Tokeny],
    ['/audit', Audit],
    ['/vzhled', Vzhled],
    ['/m/readiness', Regenerace],
    ['/m/progress', Vykonnost],
    ['/m/race-prep', Priprava],
    ['/m/costs', Naklady],
    ['/m/sheet', Tabulka],
    ['/m/body', Telo],
    ['/m/fit-import', ImportSouboru],
    ['/m/plan-ai', PlanAi],
    ['/m/ai-analysis', AiRozbor],
  ];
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
    <main>
      {#key current.page}
        <current.page {me} params={current.params} />
      {/key}
    </main>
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
  .loading {
    padding: 48px;
    color: var(--muted);
  }
  @media (max-width: 860px) {
    .shell {
      flex-direction: column;
    }
    aside {
      position: static;
      height: auto;
      flex: none;
      padding: 12px 16px;
      border-right: 0;
      border-bottom: 1px solid var(--line);
    }
  }
</style>
