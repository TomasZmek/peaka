<script lang="ts">
  import { locale, t, tn } from '../lib/i18n.svelte';
  import { get } from '../lib/api';
  import { PageHeader, Button, Notice, Empty, Segmented } from '../lib/ui';
  import PageLinks from '../components/PageLinks.svelte';
  import { route, navigate, link } from '../lib/router.svelte';
  import { km, pace, duration, num } from '../lib/format';
  import { groups, icons, label } from '../lib/activity';
  import type { ActivityList } from '../lib/types';

  // filtr žije v adrese, ať jde stránku sdílet a tlačítko Zpět funguje
  const params = $derived(new URLSearchParams(route.search));
  const typ = $derived(params.get('typ') ?? '');
  const strana = $derived(Number(params.get('strana') ?? '1') || 1);
  let q = $state(new URLSearchParams(location.search).get('q') ?? '');

  let data = $state<ActivityList | null>(null);
  let error = $state('');

  $effect(() => {
    const s = route.search;
    let stale = false;
    get<ActivityList>('/api/v1/aktivity' + s)
      .then((d) => !stale && ((data = d), (error = '')))
      .catch((e) => !stale && (error = String(e.message ?? e)));
    return () => (stale = true);
  });

  function set(changes: Record<string, string>) {
    const p = new URLSearchParams(route.search);
    for (const [k, v] of Object.entries(changes)) {
      if (v) p.set(k, v);
      else p.delete(k);
    }
    if (!('strana' in changes)) p.delete('strana');
    const s = p.toString();
    navigate('/aktivity' + (s ? '?' + s : ''), { replace: !('strana' in changes), scroll: 'strana' in changes });
  }

  let timer: ReturnType<typeof setTimeout>;
  function search() {
    clearTimeout(timer);
    timer = setTimeout(() => set({ q: q.trim() }), 250);
  }

  function dateLabel(start: string) {
    const d = new Date(start.replace(' ', 'T'));
    return d.toLocaleDateString(locale(), { weekday: 'short', day: 'numeric', month: 'numeric', year: 'numeric' });
  }
  const time = (start: string) => start.slice(11, 16);
  // u běhu tempo, jinde rychlost
  function speed(group: string, v: number | null) {
    if (v == null) return '–';
    return group === 'beh' || group === 'chuze' ? pace(v) + ' /km' : num(v * 3.6, 1) + ' km/h';
  }
</script>

<PageHeader title={t('Aktivity')}>
  {#snippet meta()}
    {#if data}
      {tn('{n} aktivita', '{n} aktivity', data.totals.count)} · {km(data.totals.distance_m, 0)} km · {duration(data.totals.duration_s)}
      {#if data.totals.elevation_m > 0}· ↑ {num(data.totals.elevation_m)} m{/if}
    {:else}&nbsp;{/if}
  {/snippet}
  {#snippet actions()}
    <input class="input search" type="search" placeholder={t('Hledat podle názvu')} aria-label={t('Hledat podle názvu')} bind:value={q} oninput={search} />
    <PageLinks parent="/app/aktivity" />
    {#if data?.can_write}<Button variant="primary" icon="plus" href="/app/aktivity/nova">{t('Zapsat aktivitu')}</Button>{/if}
  {/snippet}
  <Segmented
    label={t('Typ aktivity')}
    value={typ}
    onchange={(v) => set({ typ: v })}
    options={[{ value: '', label: t('Vše') }, ...groups().filter((g) => !data || data.groups.includes(g.id)).map((g) => ({ value: g.id as string, label: g.label, path: icons[g.id] }))]}
  />
</PageHeader>

{#if error}
  <Notice tone="bad">{t('Aktivity se nepodařilo načíst: {chyba}', { chyba: error })}</Notice>
{:else if !data}
  <div class="card list" aria-busy="true">
    {#each Array(8) as _, i (i)}<div class="row sk"></div>{/each}
  </div>
{:else if data.items.length === 0}
  <div class="card"><Empty icon={typ || params.get('q') ? 'search' : 'activity'} title={t('Nic tu není.')}>{typ || params.get('q') ? t('Zkus jiný filtr.') : t('Aktivity se objeví po synchronizaci s Garminem.')}</Empty></div>
{:else}
  <div class="card list">
    {#each data.items as a (a.id)}
      <a class="row" href="/app/aktivity/{encodeURIComponent(a.id)}" onclick={link}>
        <span class={['ico', a.group]}><svg viewBox="0 0 24 24" aria-hidden="true"><path d={icons[a.group]} /></svg></span>
        <span class="main">
          <strong>{a.name || label(a.type)}</strong>
          <span class="muted">{dateLabel(a.start)} · {time(a.start)} · {label(a.type)}</span>
        </span>
        <span class="stat big">{a.distance_m ? km(a.distance_m, 2) : '–'}<small>km</small></span>
        <span class="stat">{duration(a.duration_s)}</span>
        <span class="stat">{speed(a.group, a.avg_speed)}</span>
        <span class="stat hr">{a.avg_hr ? t('{tep} tep', { tep: num(a.avg_hr) }) : ''}</span>
      </a>
    {/each}
  </div>
  {#if data.pages > 1}
    <nav class="pager" aria-label={t('Stránky')}>
      <Button icon="arrow-left" disabled={strana <= 1} onclick={() => set({ strana: String(strana - 1) })}>{t('Novější')}</Button>
      <span class="muted">{data.page} / {data.pages}</span>
      <Button disabled={data.page >= data.pages} onclick={() => set({ strana: String(data!.page + 1) })}>{t('Starší')} →</Button>
    </nav>
  {/if}
{/if}

<style>
  .search {
    min-width: 240px;
  }
  .ico svg {
    width: 16px;
    height: 16px;
    fill: none;
    stroke: currentColor;
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .list {
    padding: 4px 0;
  }
  .row {
    display: grid;
    grid-template-columns: 40px minmax(0, 1fr) 90px 80px 100px 70px;
    gap: 14px;
    align-items: center;
    padding: 12px 20px;
    color: inherit;
    text-decoration: none;
    border-top: 1px solid var(--line-soft);
  }
  .row:first-child {
    border-top: 0;
  }
  a.row:hover {
    background: var(--surface-2);
  }
  .row.sk {
    height: 64px;
    background: linear-gradient(90deg, var(--line-soft), var(--surface-2), var(--line-soft));
    background-size: 200% 100%;
    animation: sk 1.2s infinite;
    margin: 4px 20px;
    border-radius: var(--radius-sm);
    border: 0;
  }
  @keyframes sk {
    to {
      background-position: -200% 0;
    }
  }
  .ico {
    width: 40px;
    height: 40px;
    border-radius: var(--r-md);
    display: grid;
    place-items: center;
    background: var(--line-soft);
    color: var(--text-2);
  }
  .ico.beh {
    background: var(--accent-soft);
    color: var(--accent);
  }
  .ico.kolo,
  .ico.plavani {
    background: var(--info-soft);
    color: var(--info);
  }
  .ico svg {
    width: 20px;
    height: 20px;
  }
  .main {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .main strong,
  .main span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .main span {
    font-size: var(--fs-sm);
  }
  .stat {
    font-family: var(--font-num);
    font-variant-numeric: tabular-nums;
    text-align: right;
    color: var(--text-2);
  }
  .stat.big {
    font-size: var(--fs-lg);
    font-weight: var(--fw-semibold);
    color: var(--text);
  }
  .stat small {
    font-size: var(--fs-xs);
    margin-left: 3px;
    color: var(--muted);
    font-family: var(--font);
  }
  .pager {
    display: flex;
    justify-content: center;
    align-items: center;
    gap: 16px;
    margin-top: 16px;
  }
  @media (max-width: 760px) {
    .row {
      grid-template-columns: 40px minmax(0, 1fr) auto;
      gap: 4px 12px;
      padding: 12px 16px;
    }
    .row .stat:not(.big) {
      display: none;
    }
    .search {
      min-width: 0;
      width: 100%;
    }
  }
</style>
