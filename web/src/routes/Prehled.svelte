<script lang="ts">
  import { locale, t, tn, ts } from '../lib/i18n.svelte';
  import { link } from '../lib/router.svelte';
  import { get, post, type Me } from '../lib/api';
  import type { Overview, Day } from '../lib/types';
  import { num, km, pace, duration, dayShort, when, change, clock } from '../lib/format';
  import VolumeChart from '../components/VolumeChart.svelte';
  import CheckIn from '../components/CheckIn.svelte';
  import { label } from '../lib/activity';
  import { PageHeader, Card, Stat, Button, Notice, Empty } from '../lib/ui';
  import { navState } from '../lib/nav.svelte';
  import { offline } from '../lib/offline.svelte';
  import Icon from '../components/Icon.svelte';

  let { me }: { me: Me } = $props();
  // hodnota karty modulu: desetinné číslo s tečkou naformátovat podle jazyka (1.04 → 1,04 v češtině)
  const cardValue = (v: string) => (/^-?\d+\.\d+$/.test(v) ? num(Number(v), v.split('.')[1].length) : v);
  let data = $state<Overview | null>(null);
  let error = $state('');
  let syncing = $state(false);
  let msg = $state('');

  async function load() {
    try {
      data = await get<Overview>('/api/v1/prehled');
      error = '';
    } catch (e) {
      error = (e as Error).message;
    }
  }
  load();

  async function sync() {
    syncing = true;
    msg = '';
    try {
      await post('/sync');
      msg = t('Synchronizace proběhla.');
      await load();
    } catch (e) {
      msg = t('Synchronizace selhala: {chyba}', { chyba: (e as Error).message });
    } finally {
      syncing = false;
    }
  }

  const todayLabel = $derived(new Intl.DateTimeFormat(locale(), { weekday: 'long', day: 'numeric', month: 'long' }).format(new Date()));

  const todayDay = $derived(data?.week.days.find((d) => d.date === data?.today));
  const hrvChange = $derived(data ? change(data.health.hrv.avg7, data.health.hrv.avg28) : null);
  const rhrDiff = $derived(data?.health.rhr.avg7 != null && data.health.rhr.avg28 != null ? data.health.rhr.avg7 - data.health.rhr.avg28 : null);
  const movingDiff = $derived(data ? data.week.moving_s - data.week.prev_moving_s : 0);
  const donePct = $derived(data && data.week.planned ? Math.min(100, (data.week.done / data.week.planned) * 100) : 0);

  type DayState = 'today' | 'done' | 'missed' | 'rest' | 'planned' | 'free';
  function dayState(d: Day): DayState {
    if (!data) return 'free';
    if (d.date === data.today) return 'today';
    const real = d.plans.filter((p) => p.kind !== 'rest' && p.kind !== 'blocked');
    if (!d.plans.length) return d.extra.length ? 'done' : 'free';
    if (!real.length) return 'rest';
    if (real.every((p) => p.activity || p.status === 'done')) return 'done';
    return d.date < data.today ? 'missed' : 'planned';
  }

  // rychlý zápis jedním klepnutím (#256), jen to, co je zapnuté a na co má uživatel právo
  const hasPage = (href: string) => navState.items.some((i) => i.href === href);
  const quick = $derived(
    [
      me.can.activities && { href: '/app/aktivity/nova', icon: 'activity', label: t('Aktivita') },
      hasPage('/app/m/costs') && { href: '/app/m/costs?novy=1', icon: 'wallet', label: t('Výdaj') },
      hasPage('/app/m/body') && { href: '/app/m/body', icon: 'scale', label: t('Vážení') },
    ].filter((q): q is { href: string; icon: string; label: string } => !!q),
  );

  function dayResult(d: Day): string {
    const st = dayState(d);
    const kms = [...d.plans.map((p) => p.activity?.km), ...d.extra.map((a) => a.km)].filter((v): v is number => v != null);
    const total = kms.reduce((a, b) => a + b, 0);
    if (st === 'done' || (st === 'today' && kms.length)) return total ? `${num(total, 1)} km` : t('splněno');
    return { today: t('dnes'), missed: t('nesplněno'), rest: t('volno'), planned: t('naplánováno'), free: '', done: '' }[st];
  }

</script>

<PageHeader title={t('Přehled')} eyebrow={todayLabel.charAt(0).toUpperCase() + todayLabel.slice(1)}>
  {#snippet actions()}
    {#if me.can.sync}
      <Button icon="refresh-cw" onclick={sync} busy={syncing}>{syncing ? t('Synchronizuji…') : t('Synchronizovat')}</Button>
    {/if}
  {/snippet}
</PageHeader>
{#if msg}<div class="msg" role="status"><Notice tone="info">{msg}</Notice></div>{/if}

{#snippet watchCard(w: Overview['watch'])}
  <Card title={t('Do hodinek')}>
    {#snippet actions()}<Button size="sm" variant="ghost" href={`/app/kalendar?mesic=${w.from.slice(0, 7)}`}>{t('Kalendář')}</Button>{/snippet}
    <p class="w-sum">
      {tn('Příštích 14 dní: {n} běh', 'Příštích 14 dní: {n} běhy', w.runs)}, {t('v hodinkách')} <b class="num">{w.sent}</b>{#if w.pending}, {t('nasucho připraveno')}
        <b class="num">{w.pending}</b>{/if}{#if w.issues.length}, {t('ke kontrole')} <b class="num warn">{w.issues.length}</b>{/if}
    </p>
    {#if w.pending && !w.sent}
      <p class="muted">{t('Odesílání běží nasucho: Peaka jen ukazuje, co by poslala. Zapisovat začne s')} <code>GARMIN_PUSH=zapisovat</code>.</p>
    {/if}
    {#if w.issues.length}
      <ul class="w-issues">
        {#each w.issues as i (i.plan_id)}
          <li>
            <a href={`/app/kalendar?mesic=${i.date.slice(0, 7)}`} onclick={link}>
              <span class="w-date">{dayShort(i.date)}</span>
              <span class="w-text">{i.text}</span>
              <span class={['w-why', i.kind]}>{i.kind === 'failed' ? t('nepovedlo se odeslat') : t('ke kontrole')}{i.reason ? `: ${ts(i.reason)}` : ''}</span>
            </a>
          </li>
        {/each}
      </ul>
    {:else}
      <p class="ok">{w.sent ? t('Všechny tréninky z plánu jsou převedené a v hodinkách.') : t('Všechny tréninky z plánu jsou převedené.')}</p>
    {/if}
  </Card>
{/snippet}

{#if error}
  <Notice tone="bad">{t('Přehled se nepodařilo načíst: {chyba}', { chyba: error })}</Notice>
{:else if !data}
  <div class="loading" aria-busy="true" aria-label={t('Načítám přehled')}>
    <div class="sk hero-sk"></div>
    <div class="kpis">{#each [1, 2, 3, 4] as i (i)}<div class="sk kpi-sk"></div>{/each}</div>
  </div>
{:else}
  <div class="stack">
    <!-- check-in bez spojení neuloží, data offline jsou jen pro čtení (#256) -->
    {#if me.can.wellness && !offline.saved}<div class="checkin"><CheckIn compact /></div>{/if}
    {#if quick.length}
      <nav class="quick" aria-label={t('Rychlý zápis')}>
        {#each quick as q (q.href)}
          <a href={q.href} onclick={link}><span class="qi"><Icon name="plus" size={14} /></span><Icon name={q.icon} size={18} />{q.label}</a>
        {/each}
      </nav>
    {/if}
    <section class="hero" aria-label={t('Dnes')}>
      <div class="hero-main">
        <span class="label hero-label">{t('Dnes v plánu')}</span>
        {#if todayDay?.plans.length}
          {#each todayDay.plans as p (p.id)}
            <span class="hero-title num">{p.text}</span>
            {#if p.activity}<span class="hero-sub">{t('Hotovo: {aktivita}', { aktivita: p.activity.name })}{p.activity.km ? ` · ${num(p.activity.km, 1)} km` : ''}</span>{/if}
          {/each}
        {:else}
          <span class="hero-title num">{t('Nic v plánu')}</span>
          <span class="hero-sub">{t('Volný den, nebo plán ještě není v kalendáři.')}</span>
        {/if}
      </div>
      <div class="hero-stats">
        {#if data.health.hrv.last != null}
          <div>
            <span class="hs-label">{t('HRV (7 dní)')}</span>
            <span class="hs-value num"
              >{num(data.health.hrv.avg7 ?? data.health.hrv.last)} ms
              {#if hrvChange != null}<small class={hrvChange >= -5 ? 'good' : 'low'}>{hrvChange >= 0 ? '+' : ''}{num(hrvChange)} %</small>{/if}</span
            >
          </div>
        {/if}
        {#if data.health.rhr.last != null}
          <div>
            <span class="hs-label">{t('Klidový tep')}</span>
            <span class="hs-value num"
              >{num(data.health.rhr.last)}
              {#if rhrDiff != null && Math.abs(rhrDiff) >= 1}<small class={rhrDiff < 3 ? 'good' : 'low'}>{rhrDiff > 0 ? '+' : ''}{num(rhrDiff)}</small>{/if}</span
            >
          </div>
        {/if}
        {#if data.health.sleep_s.last != null}
          <div>
            <span class="hs-label">{t('Spánek')}</span>
            <span class="hs-value num">{duration(data.health.sleep_s.last)}</span>
          </div>
        {/if}
      </div>
    </section>

    <section class="kpis" aria-label={t('Klíčová čísla')}>
      <Stat label={t('Tento týden')} value={num(data.week.km, 1)} unit="km" note={data.week.planned ? tn('splněno {hotovo} z {n} tréninku', 'splněno {hotovo} z {n} tréninků', data.week.planned, { hotovo: data.week.done }) : t('bez plánu na tento týden')}>
        {#if data.week.planned}<div class="bar" aria-hidden="true"><div style:width={`${donePct}%`}></div></div>{/if}
      </Stat>
      <Stat
        label={t('Čas v pohybu')}
        value={duration(data.week.moving_s)}
        note={Math.abs(movingDiff) < 60 ? t('stejně jako minulý týden') : movingDiff > 0 ? t('o {cas} víc než minulý týden do dneška', { cas: duration(movingDiff) }) : t('o {cas} míň než minulý týden do dneška', { cas: duration(-movingDiff) })}
      />
      {#each data.cards as c (c.module + c.title)}
        <Stat label={ts(c.title)} value={ts(cardValue(c.value))} unit={c.unit} note={ts(c.note)} tone={(c.tone as 'ok' | 'warn' | 'bad') || ''} href={c.href} />
      {/each}
      {#if data.next_race}
        {const r = $derived(data.next_race)}
        <Stat
          label={r.name}
          value={r.days}
          unit={tn('den', 'dny', r.days)}
          href="/app/zavody"
          note={`${r.distance_m ? `${km(r.distance_m, 1)} km` : ''}${r.goal_time_s ? ` · ${t('cíl {cas}', { cas: clock(r.goal_time_s) })}` : ''}${r.goal_time_s && r.distance_m ? ` · ${pace(r.distance_m / r.goal_time_s)} /km` : ''}`}
        />
      {/if}
    </section>

    <Card title={t('Plán a skutečnost')}>
      {#snippet actions()}<Button size="sm" variant="ghost" href="/app/kalendar">{t('Kalendář')}</Button>{/snippet}
      <div class="week">
        {#each data.week.days as d (d.date)}
          <div class={['day', dayState(d)]}>
            <span class="d-name">{dayShort(d.date)}</span>
            {#each d.plans as p (p.id)}<span class="d-plan">{p.text}</span>{/each}
            {#each d.extra as a (a.id)}<span class="d-plan extra">{a.name || t('Aktivita')}</span>{/each}
            {#if !d.plans.length && !d.extra.length}<span class="d-plan muted">–</span>{/if}
            <span class="d-result num">{dayResult(d)}</span>
          </div>
        {/each}
      </div>
    </Card>

    {#if data.watch.runs}
      {@render watchCard(data.watch)}
    {/if}

    {#if data.volume.length}
      <Card><VolumeChart weeks={data.volume} /></Card>
    {:else}
      <Card title={t('Kilometry po týdnech')}><Empty compact icon="trending-up" title={t('Zatím žádné běhy. Klikni na Synchronizovat.')} /></Card>
    {/if}

    <Card title={t('Poslední aktivity')} flush>
      {#snippet actions()}<Button size="sm" variant="ghost" href="/app/aktivity">{t('Všechny aktivity')}</Button>{/snippet}
      <div class="rows">
      {#each data.recent as a (a.id)}
        <a class="act" href={`/app/aktivity/${encodeURIComponent(a.id)}`} onclick={link}>
          <span class="ico" aria-hidden="true"
            ><svg width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"
              ><circle cx="14" cy="4" r="2"></circle><path d="M8 21l3-6 3 3 2 5M6 12l3-4 4 1 3 3"></path></svg
            ></span
          >
          <span class="a-main">
            <span class="a-name">{a.name || label(a.type)}</span>
            <span class="muted a-when">{when(a.start)} · {label(a.type)}</span>
          </span>
          <span class="a-stats">
            <span><b class="num">{km(a.distance_m, 1)}</b><small>km</small></span>
            <span><b class="num">{a.type.includes('running') ? pace(a.avg_speed) : clock(a.duration_s)}</b><small>{a.type.includes('running') ? '/km' : t('čas')}</small></span>
            <span><b class="num">{num(a.avg_hr)}</b><small>{t('tep')}</small></span>
            <span class="a-plan"><b class={a.plan ? 'ok' : 'muted'}>{a.plan ? t('podle plánu') : t('mimo plán')}</b><small>{a.plan ?? ''}</small></span>
          </span>
        </a>
      {:else}
        <Empty compact icon="activity" title={t('Zatím žádné aktivity.')} />
      {/each}
      </div>
    </Card>
  </div>
{/if}

<style>
  .msg {
    margin: calc(-1 * var(--sp-2)) 0 var(--sp-4);
  }
  .stack {
    display: flex;
    flex-direction: column;
    gap: var(--gap);
  }

  .hero {
    background: var(--hero-bg);
    color: var(--hero-text);
    border-radius: var(--r-xl);
    padding: 24px 28px;
    display: flex;
    flex-wrap: wrap;
    gap: 20px 40px;
    align-items: center;
    justify-content: space-between;
  }
  .hero-main {
    display: flex;
    flex-direction: column;
    gap: 6px;
    flex: 1 1 320px;
  }
  .hero-label {
    color: var(--hero-accent);
  }
  .hero-title {
    font-size: var(--fs-2xl);
    font-weight: var(--fw-semibold);
    letter-spacing: -0.01em;
  }
  .hero-sub {
    color: var(--hero-muted);
  }
  .hero-stats {
    display: flex;
    gap: 28px;
    flex-wrap: wrap;
  }
  .hero-stats div {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .hs-label {
    font-size: var(--fs-sm);
    color: var(--hero-muted);
  }
  .hs-value {
    font-size: var(--fs-xl);
    font-weight: var(--fw-semibold);
  }
  .hs-value small {
    font-size: var(--fs-md);
  }
  .good {
    color: var(--hero-ok);
  }
  .low {
    color: var(--hero-bad);
  }

  .kpis {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(180px, 1fr));
    gap: 16px;
  }
  .bar {
    height: 8px;
    margin: var(--sp-1) 0;
    border-radius: var(--r-xs);
    background: var(--line-soft);
  }
  .bar div {
    height: 8px;
    border-radius: var(--r-xs);
    background: var(--accent);
  }

  .week {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(118px, 1fr));
    gap: 10px;
  }
  .day {
    border-radius: var(--r-md);
    padding: 12px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-height: 108px;
    border: 1px solid var(--line);
    background: var(--surface);
  }
  .d-name {
    font-size: var(--fs-xs);
    font-weight: var(--fw-semibold);
    color: var(--text-2);
  }
  .d-plan {
    font-size: var(--fs-sm);
    line-height: 1.35;
  }
  .d-plan.extra {
    color: var(--text-2);
    font-style: italic;
  }
  .d-result {
    margin-top: auto;
    font-size: var(--fs-sm);
    font-weight: var(--fw-semibold);
    color: var(--muted);
  }
  .day.done {
    background: var(--accent-soft);
    border-color: var(--accent-faint);
  }
  .day.done .d-result {
    color: var(--accent-strong);
  }
  .day.today {
    background: var(--info-soft);
    border-color: var(--info);
  }
  .day.today .d-result,
  .day.planned .d-result {
    color: var(--info);
  }
  .day.missed .d-result {
    color: var(--warn);
  }
  .day.rest,
  .day.free {
    background: var(--surface-2);
  }

  .w-sum {
    margin: 0 0 8px;
  }
  .w-sum .warn,
  .w-why.failed {
    color: var(--warn);
  }
  .w-issues {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .w-issues a {
    display: grid;
    grid-template-columns: 6.5em 1fr;
    gap: 2px 12px;
    padding: 8px 0;
    border-top: 1px solid var(--line);
    color: inherit;
    text-decoration: none;
  }
  .w-date {
    color: var(--text-2);
  }
  .w-why {
    grid-column: 2;
    color: var(--text-2);
    font-size: 0.9em;
  }
  .ok {
    color: var(--ok);
    margin: 0;
  }
  .rows {
    padding: var(--sp-2) var(--sp-2) var(--sp-3);
  }
  .act {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 12px 24px;
    padding: 12px;
    border-radius: var(--r-md);
    color: var(--text);
    text-decoration: none;
  }
  .act:hover {
    background: var(--surface-2);
  }
  .ico {
    width: 44px;
    height: 44px;
    border-radius: var(--r-md);
    background: var(--accent-soft);
    color: var(--accent-strong);
    display: flex;
    align-items: center;
    justify-content: center;
    flex: none;
  }
  .a-main {
    display: flex;
    flex-direction: column;
    gap: 2px;
    flex: 1 1 200px;
    min-width: 0;
  }
  .a-name {
    font-size: var(--fs-base);
    font-weight: var(--fw-semibold);
  }
  .a-when {
    font-size: var(--fs-sm);
  }
  .a-stats {
    display: flex;
    gap: 24px;
    flex-wrap: wrap;
  }
  .a-stats > span {
    display: flex;
    flex-direction: column;
    min-width: 44px;
  }
  .a-stats b {
    font-size: var(--fs-lg);
    font-weight: var(--fw-semibold);
  }
  .a-stats small {
    font-size: var(--fs-xs);
    color: var(--muted);
  }
  .a-plan {
    min-width: 120px !important;
    max-width: 180px;
  }
  .a-plan b {
    font-size: var(--fs-sm) !important;
  }
  .a-plan small {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .ok {
    color: var(--ok);
  }
  @media (max-width: 600px) {
    .hero-stats {
      display: grid;
      grid-template-columns: repeat(3, minmax(0, 1fr));
      gap: 12px;
      width: 100%;
    }
    .hs-value {
      font-size: var(--fs-lg);
    }
    .hero-title {
      font-size: var(--fs-xl);
    }
    .kpis {
      grid-template-columns: repeat(2, minmax(0, 1fr));
      gap: 10px;
    }
    .week {
      grid-template-columns: minmax(0, 1fr);
      gap: 6px;
    }
    .day {
      min-height: 0;
      display: grid;
      grid-template-columns: 4.2em minmax(0, 1fr) auto;
      align-items: baseline;
      gap: 2px 10px;
      padding: 10px 12px;
    }
    .day .d-plan {
      grid-column: 2;
    }
    .d-result {
      grid-column: 3;
      grid-row: 1;
      margin-top: 0;
    }
    .act {
      gap: 8px 14px;
    }
    .a-main {
      flex-basis: calc(100% - 60px);
    }
    .a-stats {
      gap: 18px;
      padding-left: 58px;
    }
    .a-plan small {
      display: none;
    }
    .a-plan {
      min-width: 0 !important;
    }
  }

  .loading {
    display: flex;
    flex-direction: column;
    gap: var(--gap);
  }
  .sk {
    background: var(--line-soft);
    border-radius: var(--radius);
    animation: pulse 1.4s ease-in-out infinite;
  }
  .hero-sk {
    height: 120px;
  }
  .kpi-sk {
    height: 118px;
  }
  @keyframes pulse {
    50% {
      opacity: 0.5;
    }
  }
  /* rychlý zápis: jen na telefonu, na desktopu jsou akce na svých stránkách (#256) */
  .quick {
    display: none;
  }
  @media (max-width: 860px) {
    /* telefon: nahoře „co mám dnes“, pod tím rychlý zápis a ranní check-in */
    .hero {
      order: -2;
    }
    .quick {
      order: -1;
      display: grid;
      grid-auto-flow: column;
      grid-auto-columns: 1fr;
      gap: var(--sp-2);
    }
    .quick a {
      position: relative;
      display: flex;
      flex-direction: column;
      align-items: center;
      justify-content: center;
      gap: var(--sp-1);
      min-height: 64px;
      border: 1px solid var(--line);
      border-radius: var(--r-md);
      background: var(--surface);
      color: var(--text);
      font-size: var(--fs-sm);
      font-weight: var(--fw-medium);
      text-decoration: none;
    }
    .quick a :global(.icon) {
      color: var(--accent);
    }
    .quick .qi {
      position: absolute;
      top: 6px;
      right: 8px;
      color: var(--muted);
    }
    .quick .qi :global(.icon) {
      color: var(--muted);
    }
  }
</style>
