<script lang="ts">
  import { Button, Notice, PageHeader, Skeleton, Toast } from '../lib/ui';
  import { onDestroy } from 'svelte';
  import { locale, t, tn } from '../lib/i18n.svelte';
  import { get, post, del } from '../lib/api';
  import PageLinks from '../components/PageLinks.svelte';
  import { route, navigate, link } from '../lib/router.svelte';
  import { num, dm } from '../lib/format';
  import { icons } from '../lib/activity';
  import type { CalMonth, CalPlan, PlanMoved } from '../lib/types';
  import PlanDialog from '../components/PlanDialog.svelte';

  const mesic = $derived(new URLSearchParams(route.search).get('mesic') ?? '');
  let data = $state<CalMonth | null>(null);
  /** Hodinky: ciferník s řemínkem. */
  const watchIcon = 'M9 2h6l1 4H8zM8 18h8l-1 4H9zM8 6h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2zM12 9.5V12l1.5 1.5';
  /** Nadcházející tréninky, které podle kalendáře Garminu v hodinkách chybí. */
  const missing = $derived(
    (data?.weeks ?? []).flatMap((w) => w.days.flatMap((d) => d.plans.filter((p) => p.in_watch === false).map((p) => ({ date: d.date, text: p.text })))),
  );
  let error = $state('');
  let reload = $state(0);

  $effect(() => {
    const m = mesic;
    void reload;
    let stale = false;
    get<CalMonth>('/api/v1/kalendar' + (m ? '?mesic=' + m : ''))
      .then((d) => !stale && ((data = d), (error = '')))
      .catch((e) => !stale && (error = String(e.message ?? e)));
    return () => (stale = true);
  });

  const go = (m: string) => navigate('/kalendar?mesic=' + m, { replace: true, scroll: false });
  const title = $derived.by(() => {
    if (!data) return '';
    const [y, m] = data.month.split('-').map(Number);
    const s = new Date(y, m - 1, 1).toLocaleDateString(locale(), { month: 'long', year: 'numeric' });
    return s.charAt(0).toUpperCase() + s.slice(1);
  });

  // dialog plánu
  let dlgOpen = $state(false);
  let dlgPlan = $state<CalPlan | null>(null);
  let dlgDate = $state('');
  function openPlan(p: CalPlan | null, date: string) {
    if (!data?.can_write || justDragged) return;
    dlgPlan = p;
    dlgDate = date;
    dlgOpen = true;
  }

  // blokace
  let blk = $state({ start_date: '', end_date: '', kind: 'vacation', note: '' });
  let blkError = $state('');
  async function addBlock(e: SubmitEvent) {
    e.preventDefault();
    blkError = '';
    try {
      await post('/api/v1/kalendar/blokace', blk);
      blk = { start_date: '', end_date: '', kind: 'vacation', note: '' };
      reload++;
    } catch (err) {
      blkError = (err as Error).message;
    }
  }
  async function removeBlock(id: string) {
    if (!confirm(t('Smazat blokaci?'))) return;
    try {
      await del('/api/v1/kalendar/blokace/' + encodeURIComponent(id));
      reload++;
    } catch (err) {
      blkError = (err as Error).message;
    }
  }

  // ---------- přesun přetažením (#251) ----------
  // Myš: táhnout po pohybu o pár pixelů. Dotyk: podržet, pak táhnout (krátký pohyb = posun stránky).
  // Bez myši: v dialogu tréninku „Přesunout na“.
  type Drag = { p: CalPlan; from: string; x: number; y: number; over: string | null; ok: boolean };
  let drag = $state<Drag | null>(null);
  let pend: { p: CalPlan; from: string; x0: number; y0: number; touch: boolean; timer?: ReturnType<typeof setTimeout> } | null = null;
  let justDragged = false;
  let scrollV = 0;
  let raf = 0;
  type ToastData = { key: number; message: string; note?: string; tone: 'ok' | 'warn' | 'bad' | 'info'; undo?: () => void };
  let toast = $state<ToastData | null>(null);
  let polls = 0;

  // přesunout jde jakýkoli trénink kromě hotového, z jakéhokoli dne na jakýkoli den (#288)
  const movable = (p: CalPlan) => !!data?.can_write && p.state !== 'done' && p.status !== 'done';

  function down(e: PointerEvent, p: CalPlan, from: string) {
    if (!movable(p) || (e.pointerType === 'mouse' && e.button !== 0)) return;
    const touch = e.pointerType !== 'mouse';
    pend = { p, from, x0: e.clientX, y0: e.clientY, touch };
    if (touch) {
      pend.timer = setTimeout(() => pend && begin(pend.x0, pend.y0), 450);
      window.addEventListener('touchmove', tmove, { passive: false });
      window.addEventListener('touchend', end);
      window.addEventListener('touchcancel', cancel);
    } else {
      window.addEventListener('pointermove', pmove);
      window.addEventListener('pointerup', end);
      window.addEventListener('pointercancel', cancel);
    }
    window.addEventListener('keydown', esc);
  }
  function pmove(e: PointerEvent) {
    if (drag) return update(e.clientX, e.clientY);
    if (pend && Math.hypot(e.clientX - pend.x0, e.clientY - pend.y0) > 6) begin(e.clientX, e.clientY);
  }
  function tmove(e: TouchEvent) {
    const tt = e.touches[0];
    if (!tt) return;
    if (drag) {
      e.preventDefault(); // stránka se při tažení neposouvá
      return update(tt.clientX, tt.clientY);
    }
    // pohyb před podržením = posun stránky, ne přesun
    if (pend && Math.hypot(tt.clientX - pend.x0, tt.clientY - pend.y0) > 8) cancel();
  }
  function begin(x: number, y: number) {
    if (!pend) return;
    drag = { p: pend.p, from: pend.from, x, y, over: null, ok: false };
    if (pend.touch) navigator.vibrate?.(10);
    update(x, y);
    raf = requestAnimationFrame(autoscroll);
  }
  function update(x: number, y: number) {
    if (!drag || !data) return;
    const el = document.elementFromPoint(x, y)?.closest<HTMLElement>('[data-date]');
    const over = el?.dataset.date ?? null;
    Object.assign(drag, { x, y, over, ok: !!over && over !== drag.from });
    // u okraje okna se stránka posouvá
    const edge = 72;
    scrollV = y < edge ? -Math.ceil((edge - y) / 6) : y > innerHeight - edge ? Math.ceil((y - innerHeight + edge) / 6) : 0;
  }
  function autoscroll() {
    if (!drag) return;
    if (scrollV) {
      scrollBy(0, scrollV);
      update(drag.x, drag.y);
    }
    raf = requestAnimationFrame(autoscroll);
  }
  function end() {
    const d = drag;
    cleanup();
    if (!d) return;
    // klik po puštění nemá otevřít dialog
    justDragged = true;
    setTimeout(() => (justDragged = false), 0);
    if (d.ok && d.over) moveTo(d.p, d.from, d.over);
  }
  function cancel() {
    cleanup();
  }
  function esc(e: KeyboardEvent) {
    if (e.key === 'Escape') cleanup();
  }
  function cleanup() {
    if (pend?.timer) clearTimeout(pend.timer);
    pend = null;
    drag = null;
    scrollV = 0;
    cancelAnimationFrame(raf);
    window.removeEventListener('pointermove', pmove);
    window.removeEventListener('pointerup', end);
    window.removeEventListener('pointercancel', cancel);
    window.removeEventListener('touchmove', tmove);
    window.removeEventListener('touchend', end);
    window.removeEventListener('touchcancel', cancel);
    window.removeEventListener('keydown', esc);
  }
  onDestroy(cleanup);

  /** Přesun položky v načteném měsíci hned (odpověď serveru pak kalendář načte znovu). */
  function shift(id: string, from: string, to: string) {
    const days = data?.weeks.flatMap((w) => w.days) ?? [];
    const src = days.find((d) => d.date === from);
    const dst = days.find((d) => d.date === to);
    const i = src?.plans.findIndex((x) => x.id === id) ?? -1;
    if (!src || i < 0) return;
    const [p] = src.plans.splice(i, 1);
    dst?.plans.push(p);
  }

  async function moveTo(p: CalPlan, from: string, to: string, undo = false) {
    shift(p.id, from, to);
    try {
      const r = await post<PlanMoved>('/api/v1/plan/' + encodeURIComponent(p.id) + '/presun', { date: to });
      moved(p, r, undo);
    } catch (err) {
      toast = { key: Date.now(), message: t('Trénink se nepodařilo přesunout: {chyba}', { chyba: (err as Error).message }), tone: 'bad' };
    }
    reload++;
  }

  function moved(p: CalPlan, r: PlanMoved, undo = false) {
    const block = r.block ? t('Pozor: {blokace} ({den})', { den: dayShort(r.date), blokace: blockLabel(r.block, r.block) }) : '';
    toast = undo
      ? { key: Date.now(), message: t('Vráceno na {den}', { den: dayShort(r.date) }), tone: 'info' }
      : {
          key: Date.now(),
          message: t('Přesunuto na {den}', { den: dayShort(r.date) }),
          note: block,
          tone: block ? 'warn' : 'ok',
          undo: () => {
            toast = null;
            moveTo(p, r.date, r.from, true);
          },
        };
    polls = 6;
    reload++;
  }

  // dokud se přesunutý trénink odesílá do hodinek, kalendář se po chvíli načte znovu (nejvýš 6×)
  $effect(() => {
    const queued = data?.weeks.some((w) => w.days.some((d) => d.plans.some((p) => p.workout?.push?.state === 'queued')));
    if (!queued || polls <= 0) return;
    const tm = setTimeout(() => {
      polls--;
      reload++;
    }, 5000);
    return () => clearTimeout(tm);
  });

  const stateLabel = $derived<Record<string, string>>({
    done: t('splněno'),
    missed: t('bez aktivity'),
    skipped: t('vynecháno'),
    rest: t('volno'),
    planned: t('naplánováno'),
  });
  // popisky z jádra jsou česky; v jazyce rozhraní podle klíče (#217, kódy z backendu #220)
  const statusLabel = (k: string, fallback: string) =>
    ({ planned: t('naplánováno'), modified: t('upraveno'), done: t('hotovo'), skipped: t('vynecháno') })[k] ?? fallback;
  const blockLabel = (k: string, fallback: string) =>
    ({ vacation: t('dovolená'), travel: t('služebka'), illness: t('nemoc'), other: t('jiné') })[k] ?? fallback;
  const dayNum = (d: string) => Number(d.slice(8));
  const fmtDate = (d: string) => dm(d);
  const dayShort = (d: string) => new Date(d + 'T12:00:00').toLocaleDateString(locale(), { weekday: 'short', day: 'numeric', month: 'numeric' });
  const dayName = (d: string) => new Date(d + 'T12:00:00').toLocaleDateString(locale(), { weekday: 'long', day: 'numeric', month: 'numeric' });
  // zkratky dnů v týdnu podle jazyka (pondělí 5. 1. 2026)
  const weekdays = $derived(
    Array.from({ length: 7 }, (_, i) => {
      const s = new Date(2026, 0, 5 + i).toLocaleDateString(locale(), { weekday: 'short' }).replace('.', '');
      return s.charAt(0).toUpperCase() + s.slice(1);
    }),
  );
</script>

<PageHeader title={title || t('Kalendář')}>
  {#snippet meta()}
    {#if data}
      {t('{km} km běhu', { km: num(data.km, 0) })} · {tn('splněno {hotovo} z {n} tréninku', 'splněno {hotovo} z {n} tréninků', data.planned, { hotovo: data.done })}
    {:else}&nbsp;{/if}
  {/snippet}
  {#snippet actions()}
    {#if data}
      <nav class="nav" aria-label={t('Měsíc')}>
        <PageLinks parent="/app/kalendar" />
        <Button icon="chevron-left" label={t('Předchozí měsíc')} onclick={() => go(data!.prev)} />
        <Button onclick={() => navigate('/kalendar', { replace: true, scroll: false })}>{t('Dnes')}</Button>
        <Button icon="chevron-right" label={t('Další měsíc')} onclick={() => go(data!.next)} />
      </nav>
    {/if}
  {/snippet}
</PageHeader>

{#if error}
  <Notice tone="bad">{t('Kalendář se nepodařilo načíst: {chyba}', { chyba: error })}</Notice>
{:else if !data}
  <div aria-busy="true"><Skeleton height="640px" /></div>
{:else}
  {#if missing.length}
    <div class="notice watchwarn" role="status">
      <b>{tn('{n} trénink v příštích dvou týdnech není v hodinkách:', '{n} tréninky v příštích dvou týdnech nejsou v hodinkách:', missing.length)}</b>
      {missing.map((m) => `${fmtDate(m.date)} ${m.text}`).join(' · ')}
    </div>
  {/if}
  <div class={['card cal', { dragging: !!drag }]}>
    <div class="grid hdr" aria-hidden="true">
      {#each weekdays as w (w)}<div>{w}</div>{/each}
      <div class="wkh">{t('Týden')}</div>
    </div>
    {#each data.weeks as w (w.week)}
      <div class={['grid week', { empty: !w.planned && !w.km }]}>
        {#each w.days as d (d.date)}
          <div
            class={[
              'day',
              { out: !d.in_month, today: d.date === data.today, blk: !!d.block, past: d.date < data.today },
              drag?.over === d.date && d.date !== drag.from && (drag.ok ? (d.block ? 'drop warn' : 'drop') : 'nodrop'),
            ]}
            aria-label={dayName(d.date)}
            data-date={d.date}
          >
            <div class="dh">
              <span class="dn"><span class="num">{dayNum(d.date)}</span><span class="mob">{dayName(d.date)}</span></span>
              {#if data.can_write}
                <button class="add" title={t('Přidat trénink')} aria-label={t('Přidat trénink na {datum}', { datum: fmtDate(d.date) })} onclick={() => openPlan(null, d.date)}>+</button>
              {/if}
            </div>
            {#if d.block}<div class="bl">{blockLabel(d.block.kind, d.block.label)}</div>{/if}
            {#each d.races as r (r)}<div class="race">🏁 {r}</div>{/each}
            {#each d.plans as p (p.id)}
              <div class={['pc', p.state, { nowatch: p.in_watch === false, dragging: drag?.p.id === p.id, movable: movable(p) }]}>
                <button
                  class="plan"
                  onpointerdown={(e) => down(e, p, d.date)}
                  oncontextmenu={(e) => (pend || drag) && e.preventDefault()}
                  title={`${stateLabel[p.state]}${p.in_watch === false ? ` · ${t('není v hodinkách')}` : ''}${p.feeling ? ' · ' + p.feeling : ''}`}
                  onclick={() => openPlan(p, d.date)}
                  disabled={!data.can_write}
                >
                  <i aria-hidden="true"></i><span>{p.text}</span>
                  <span class="sr-only">({stateLabel[p.state]}{p.in_watch === false ? `, ${t('není v hodinkách')}` : ''})</span>
                </button>
                {#if p.watch || p.act || p.moved_from || (p.workout?.push && p.state === 'planned') || (p.workout?.status === 'review' && p.state === 'planned')}
                  <div class="pf">
                    {#if p.moved_from}
                      <span class="mv" title={t('Přesunuto z {den}', { den: dayName(p.moved_from) })}>↷<span aria-hidden="true">{fmtDate(p.moved_from)}</span><span class="sr-only">{t('Přesunuto z {den}', { den: dayName(p.moved_from) })}</span></span>
                    {/if}
                    {#if p.state === 'planned' && p.workout?.push?.state === 'queued'}
                      <span class="pw q" role="status">{t('odesílá se')}<span class="sr-only">{t('do hodinek')}</span></span>
                    {:else if p.state === 'planned' && p.workout?.push?.state === 'failed'}
                      <span class="rv" title={t('Odeslání se nepovedlo: {duvod}', { duvod: p.workout.push.note })}>⚠<span aria-hidden="true">{t('nejde do hodinek')}</span><span class="sr-only">{t('Odeslání se nepovedlo: {duvod}', { duvod: p.workout.push.note })}</span></span>
                    {/if}
                    {#if p.workout?.status === 'review' && p.state === 'planned' && !p.watch}
                      <span class="rv" title={t('Ke kontrole: {duvod}', { duvod: p.workout.reason })}>⚠<span aria-hidden="true">{t('ke kontrole')}</span><span class="sr-only">{t('Trénink nejde převést: {duvod}', { duvod: p.workout.reason })}</span></span>
                    {/if}
                    {#if p.watch}
                      <span class="pw" title={t('V hodinkách: {nazev}', { nazev: p.watch.name })}>
                        <svg viewBox="0 0 24 24" aria-hidden="true"><path d={watchIcon} /></svg>{#if !p.act}<span aria-hidden="true">{t('v hodinkách')}</span>{/if}<span class="sr-only">{t('V hodinkách: {nazev}', { nazev: p.watch.name })}</span>
                      </span>
                    {/if}
                    {#if p.act}
                      <a class={['act', p.act.group]} href="/app/aktivity/{encodeURIComponent(p.act.id)}" onclick={link} title={t('Splněno: {nazev}', { nazev: p.act.name })}>
                        <svg viewBox="0 0 24 24" aria-hidden="true"><path d={icons[p.act.group]} /></svg>
                        {p.act.km ? num(p.act.km, 1) + ' km' : p.act.name}
                      </a>
                    {/if}
                  </div>
                {/if}
              </div>
            {/each}
            {#each d.watch as wt, i (i)}
              <div class="watch" title={t('V kalendáři Garminu: {nazev}', { nazev: wt.name })}>
                <svg viewBox="0 0 24 24" aria-hidden="true"><path d={watchIcon} /></svg>
                <span class="sr-only">{t('V hodinkách:')}</span><span class="wn">{wt.name}</span>
              </div>
            {/each}
            {#each d.acts as a (a.id)}
              <a class={['act', a.group, { paired: a.paired }]} href="/app/aktivity/{encodeURIComponent(a.id)}" onclick={link} title={a.name}>
                <svg viewBox="0 0 24 24" aria-hidden="true"><path d={icons[a.group]} /></svg>
                {a.km ? num(a.km, 1) + ' km' : a.name}
              </a>
            {/each}
          </div>
        {/each}
        <div class="wk">
          <b>{num(w.km, 1)}<small> km</small></b>
          {#if w.plan_km > 0}<small class="plan-km" title={t('Plánované km podle převedených tréninků (odhad)')}>{t('plán')}<br />{t('cca {km} km', { km: num(w.plan_km, 0) })}</small>{/if}
          {#if w.planned}
            <span class="ring" style:--p={w.done / w.planned} title={t('Splněno {hotovo} z {plan}', { hotovo: w.done, plan: w.planned })}>{w.done}/{w.planned}</span>
          {/if}
        </div>
      </div>
    {/each}
  </div>

  <ul class="legend muted" aria-label={t('Legenda')}>
    <li><i class="done"></i>{t('splněno')}</li>
    <li><i class="missed"></i>{t('minulý trénink bez aktivity')}</li>
    <li><i class="skipped"></i>{t('vynecháno')}</li>
    <li><i class="planned"></i>{t('naplánováno')}</li>
    <li><i class="rest"></i>{t('volno')}</li>
    {#if data.watch_synced}
      <li><svg class="lw" viewBox="0 0 24 24" aria-hidden="true"><path d={watchIcon} /></svg>{t('v hodinkách (kalendář Garminu)')}</li>
      <li><i class="nowatch-l"></i>{t('v příštích dvou týdnech, ale v hodinkách chybí')}</li>
    {/if}
  </ul>

  <section class="card blocks">
    <h2>{t('Blokace')}</h2>
    <p class="muted small">{t('Dovolená, služebka nebo nemoc. Dny v blokaci se v kalendáři zvýrazní.')}</p>
    {#if data.blocks.length}
      <ul>
        {#each data.blocks as b (b.id)}
          <li>
            <span class="pill">{blockLabel(b.kind, b.label)}</span>
            <span>{fmtDate(b.start)} – {fmtDate(b.end)}</span>
            {#if b.note}<span class="muted">{b.note}</span>{/if}
            {#if data.can_write && b.manual}<button class="link" onclick={() => removeBlock(b.id)}>{t('Smazat')}</button>{/if}
          </li>
        {/each}
      </ul>
    {/if}
    {#if data.can_write}
      <form class="bform" onsubmit={addBlock}>
        <label>{t('Od')}<input type="date" bind:value={blk.start_date} required /></label>
        <label>{t('Do')}<input type="date" bind:value={blk.end_date} required /></label>
        <label>{t('Druh')}
          <select bind:value={blk.kind}>{#each data.block_kinds as [k, l] (k)}<option value={k}>{blockLabel(k, l)}</option>{/each}</select>
        </label>
        <label class="grow">{t('Poznámka')}<input bind:value={blk.note} maxlength="500" /></label>
        <button class="btn">{t('Přidat blokaci')}</button>
      </form>
      {#if blkError}<p class="msg-err" role="alert">{blkError}</p>{/if}
    {/if}
  </section>

  <PlanDialog
    bind:open={dlgOpen}
    plan={dlgPlan}
    date={dlgDate}
    statuses={data.plan_status.map(([k, l]) => [k, statusLabel(k, l)] as [string, string])}
    easy={data.easy_pace}
    onsaved={() => reload++}
    onmoved={(p, r) => moved(p, r)}
  />
  {#if drag}
    <div class="ghost" style:left="{drag.x}px" style:top="{drag.y}px" aria-hidden="true">{drag.p.text}</div>
  {/if}
{/if}
{#if toast}
  {#key toast.key}
    <Toast message={toast.message} note={toast.note} tone={toast.tone} action={toast.undo ? t('Zpět') : ''} onaction={toast.undo} ondismiss={() => (toast = null)} />
  {/key}
{/if}

<style>
  .nav {
    display: flex;
    gap: 8px;
  }
  .cal {
    padding: 0;
    overflow: hidden;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(7, minmax(0, 1fr)) 84px;
  }
  .hdr div {
    padding: 10px 10px 8px;
    font-size: var(--fs-xs);
    font-weight: var(--fw-semibold);
    color: var(--muted);
    text-transform: uppercase;
    letter-spacing: 0.06em;
    border-bottom: 1px solid var(--line);
  }
  .hdr .wkh {
    text-align: right;
  }
  .week + .week {
    border-top: 1px solid var(--line-soft);
  }
  .day {
    min-height: 108px;
    padding: 6px 6px 8px;
    border-left: 1px solid var(--line-soft);
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
  }
  .day:first-child {
    border-left: 0;
  }
  .day.out {
    background: var(--surface-2);
  }
  .day.out > :not(.dh) {
    opacity: 0.55;
  }
  .day.blk {
    background: repeating-linear-gradient(135deg, var(--surface), var(--surface) 8px, var(--line-soft) 8px, var(--line-soft) 16px);
  }
  .dh {
    display: flex;
    justify-content: space-between;
    align-items: center;
    height: 24px;
  }
  .dn {
    font-family: var(--font-num);
    font-size: var(--fs-sm);
    color: var(--muted);
    padding: 0 4px;
  }
  .today .dn {
    background: var(--accent);
    color: #fff;
    border-radius: var(--r-full);
    min-width: 24px;
    text-align: center;
    font-weight: var(--fw-semibold);
  }
  .mob {
    display: none;
  }
  .add {
    border: 0;
    background: none;
    color: var(--muted);
    font-size: var(--fs-lg);
    line-height: 1;
    width: 24px;
    height: 24px;
    border-radius: var(--r-xs);
    cursor: pointer;
    opacity: 0;
  }
  .day:hover .add,
  .add:focus-visible {
    opacity: 1;
  }
  .add:hover {
    background: var(--line-soft);
    color: var(--text);
  }
  .bl {
    font-size: var(--fs-2xs);
    font-weight: var(--fw-semibold);
    text-transform: uppercase;
    letter-spacing: 0.05em;
    color: var(--warn);
    padding: 0 4px;
  }
  .race {
    font-size: var(--fs-xs);
    font-weight: var(--fw-semibold);
    color: var(--accent-strong);
    padding: 2px 4px;
  }
  .plan {
    display: flex;
    gap: 6px;
    align-items: flex-start;
    text-align: left;
    font: inherit;
    font-size: var(--fs-xs);
    line-height: 1.3;
    padding: 4px 6px;
    border: 0;
    border-radius: var(--r-xs);
    background: transparent;
    color: var(--text);
    cursor: pointer;
    min-width: 0;
    width: 100%;
  }
  /* karta tréninku: plán + trénink v hodinkách + splněná aktivita (#127) */
  .pc {
    border-radius: var(--r-xs);
    background: var(--line-soft);
    min-width: 0;
  }
  .pf {
    display: flex;
    align-items: center;
    gap: 2px;
    padding: 0 4px 3px 18px;
    min-width: 0;
  }
  .pf .act {
    padding: 1px 4px;
  }
  .pw {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    padding: 1px 2px;
    font-size: var(--fs-2xs);
    color: var(--info);
  }
  .rv {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    padding: 1px 2px;
    font-size: var(--fs-2xs);
    color: var(--warn);
  }
  .pw svg {
    width: 14px;
    height: 14px;
    fill: none;
    stroke: currentColor;
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .plan:disabled {
    cursor: default;
  }
  .plan span:not(.sr-only) {
    overflow: hidden;
    display: -webkit-box;
    -webkit-line-clamp: 3;
    line-clamp: 3;
    -webkit-box-orient: vertical;
    overflow-wrap: anywhere;
  }
  .plan i,
  .legend i {
    flex: none;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    margin-top: 4px;
    background: var(--muted);
  }
  .pc.done {
    background: color-mix(in srgb, var(--ok) 12%, transparent);
  }
  .done i,
  .legend i.done {
    background: var(--ok);
  }
  .pc.missed {
    background: color-mix(in srgb, var(--warn) 12%, transparent);
  }
  .missed i,
  .legend i.missed {
    background: var(--warn);
  }
  .pc.skipped .plan span {
    text-decoration: line-through;
    color: var(--muted);
  }
  .skipped i,
  .legend i.skipped {
    background: var(--bad);
  }
  .pc.rest {
    background: none;
  }
  .pc.rest .plan {
    color: var(--muted);
  }
  .rest i,
  .legend i.rest {
    background: transparent;
    border: 1.5px solid var(--muted);
  }
  .planned i,
  .legend i.planned {
    background: var(--info);
  }
  /* přesun přetažením (#251) */
  .pc.movable .plan {
    -webkit-touch-callout: none;
    user-select: none;
    -webkit-user-select: none;
  }
  @media (pointer: fine) {
    .pc.movable .plan {
      cursor: grab;
    }
  }
  .pc.dragging {
    opacity: 0.4;
  }
  .day.drop {
    background: color-mix(in srgb, var(--accent) 12%, var(--surface));
    box-shadow: inset 0 0 0 2px var(--accent);
  }
  .day.drop.warn {
    background: color-mix(in srgb, var(--warn) 14%, var(--surface));
    box-shadow: inset 0 0 0 2px var(--warn);
  }
  .day.nodrop {
    cursor: not-allowed;
  }
  .ghost {
    position: fixed;
    z-index: 70;
    pointer-events: none;
    transform: translate(-50%, -120%);
    max-width: 220px;
    padding: 6px 10px;
    border-radius: var(--r-sm);
    background: var(--surface);
    color: var(--text);
    box-shadow: var(--shadow-3);
    border: 1px solid var(--accent);
    font-size: var(--fs-xs);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .mv {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    padding: 1px 2px;
    font-size: var(--fs-2xs);
    color: var(--muted);
  }
  .pw.q {
    color: var(--muted);
  }
  .pc.nowatch {
    box-shadow: inset 0 0 0 1.5px var(--warn);
  }
  .legend i.nowatch-l {
    background: transparent;
    border-radius: var(--r-xs);
    box-shadow: inset 0 0 0 1.5px var(--warn);
  }
  .watch {
    display: flex;
    align-items: center;
    gap: 4px;
    font-size: var(--fs-xs);
    color: var(--info);
    padding: 2px 6px;
    min-width: 0;
  }
  .wn {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .watch svg,
  .legend .lw {
    flex: none;
    width: 14px;
    height: 14px;
    fill: none;
    stroke: currentColor;
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .legend .lw {
    color: var(--info);
  }
  .watchwarn {
    margin-bottom: var(--gap);
  }
  .act {
    display: flex;
    align-items: center;
    gap: 4px;
    font-size: var(--fs-xs);
    font-family: var(--font-num);
    color: var(--text-2);
    text-decoration: none;
    padding: 2px 6px;
    border-radius: var(--r-xs);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .act:hover {
    background: var(--line-soft);
    color: var(--text);
  }
  .act svg {
    flex: none;
    width: 14px;
    height: 14px;
    fill: none;
    stroke: currentColor;
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .act.beh {
    color: var(--accent);
  }
  .act:not(.paired) {
    font-weight: var(--fw-semibold);
  }
  .wk {
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    gap: 8px;
    padding: 10px 12px;
    border-left: 1px solid var(--line);
    background: var(--surface-2);
  }
  .wk b {
    font-family: var(--font-num);
    font-size: var(--fs-base);
  }
  .wk small {
    font-weight: 400;
    color: var(--muted);
    font-size: var(--fs-xs);
  }
  .wk .plan-km {
    text-align: right;
    line-height: 1.2;
  }
  .ring {
    --p: 0;
    display: grid;
    place-items: center;
    width: 40px;
    height: 40px;
    border-radius: 50%;
    font-size: var(--fs-2xs);
    font-family: var(--font-num);
    font-weight: var(--fw-semibold);
    background:
      radial-gradient(closest-side, var(--surface-2) 76%, transparent 78%),
      conic-gradient(var(--ok) calc(var(--p) * 100%), var(--line) 0);
  }
  .legend {
    display: flex;
    flex-wrap: wrap;
    gap: 6px 18px;
    list-style: none;
    padding: 0;
    margin: 12px 4px 24px;
    font-size: var(--fs-sm);
  }
  .legend li {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .legend i {
    margin-top: 0;
  }
  .blocks h2 {
    font-size: var(--fs-base);
    margin: 0 0 4px;
  }
  .small {
    font-size: var(--fs-sm);
    margin: 0 0 12px;
  }
  .blocks ul {
    list-style: none;
    padding: 0;
    margin: 0 0 16px;
  }
  .blocks li {
    display: flex;
    gap: 12px;
    align-items: center;
    padding: 8px 0;
    border-top: 1px solid var(--line-soft);
    flex-wrap: wrap;
  }
  .pill {
    font-size: var(--fs-xs);
    font-weight: var(--fw-semibold);
    padding: 2px 10px;
    border-radius: var(--r-full);
    background: color-mix(in srgb, var(--warn) 14%, transparent);
    color: var(--warn);
  }
  .link {
    margin-left: auto;
    border: 0;
    background: none;
    color: var(--bad);
    cursor: pointer;
    font: inherit;
    font-size: var(--fs-sm);
  }
  .bform {
    display: flex;
    gap: 10px;
    align-items: flex-end;
    flex-wrap: wrap;
  }
  .bform label {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: var(--fs-sm);
    color: var(--text-2);
  }
  .bform .grow {
    flex: 1;
    min-width: 160px;
  }
  .bform input,
  .bform select {
    font: inherit;
    font-size: var(--fs-base);
    padding: 9px 10px;
    border: 1px solid var(--line);
    border-radius: var(--radius-sm);
    background: var(--surface);
    color: var(--text);
  }
  .err {
    color: var(--bad);
  }

  /* mobil: místo mřížky seznam dnů, prázdné dny mimo dnešek se skryjí */
  @media (max-width: 760px) {
    .hdr {
      display: none;
    }
    .grid.week {
      display: flex;
      flex-direction: column;
    }
    .day {
      min-height: 0;
      border-left: 0;
      border-top: 1px solid var(--line-soft);
      padding: 10px 14px;
    }
    .day.out {
      display: none;
    }
    .day:not(.today):not(:has(.plan, .act, .race, .bl)) {
      display: none;
    }
    /* při přesunu tréninku jsou vidět i prázdné dny, kam ho jde pustit (#251) */
    .cal.dragging .day:not(.past):not(.out) {
      display: flex;
    }
    .mob {
      display: inline;
    }
    .num {
      display: none;
    }
    .week.empty .wk {
      display: none;
    }
    .today .dn {
      padding: 0 10px;
    }
    .dn {
      font-family: var(--font);
      color: var(--text);
      font-weight: var(--fw-semibold);
    }
    .add {
      opacity: 1;
    }
    .wk {
      flex-direction: row;
      justify-content: space-between;
      align-items: center;
      border-left: 0;
      border-top: 1px solid var(--line);
      padding: 8px 14px;
    }
    .plan {
      font-size: var(--fs-md);
    }
  }
</style>
