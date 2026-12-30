<script lang="ts">
  // Váha jako jedna řada (#245): vážení z Garminu, ruční zápis a složení těla. Body = poslední vážení dne,
  // čára = 7denní průměr (vzor: Withings, Happy Scale, Libra: průměr ukazuje trend, denní výkyvy jsou šum).
  // Rychlý zápis datum + kg; smazat jde jen vlastní ruční zápis.
  import { Badge, Button, Card, Field, Notice, Segmented } from '../lib/ui';
  import { t, tn } from '../lib/i18n.svelte';
  import { get, post, del } from '../lib/api';
  import { num, dm } from '../lib/format';

  type Point = { id: string; date: string; time: string; kg: number; source: string; origin: string; avg7: number | null };
  type Data = { points: Point[]; count: number; can_write: boolean };

  let data = $state<Data | null>(null);
  let error = $state('');
  let range = $state<7 | 90 | 365>(90);
  // místní datum (toISOString by po půlnoci dával včerejšek v UTC)
  const today = new Date(Date.now() - new Date().getTimezoneOffset() * 6e4).toISOString().slice(0, 10);
  let f = $state({ date: today, kg: '' });
  let formError = $state('');
  let busy = $state(false);

  async function load() {
    try {
      data = await get<Data>('/m/body/vaha');
      error = '';
    } catch (e) {
      error = (e as Error).message;
    }
  }
  load();

  async function save(e: SubmitEvent) {
    e.preventDefault();
    busy = true;
    try {
      // dnešní zápis s aktuálním časem, ať je poslední vážení dne (ranní vážení z Garminu má čas)
      const now = new Date();
      const time = f.date === today ? `${String(now.getHours()).padStart(2, '0')}:${String(now.getMinutes()).padStart(2, '0')}` : '';
      await post('/m/body/vaha', { date: f.date, time, kg: f.kg });
      f = { date: today, kg: '' };
      formError = '';
      await load();
    } catch (err) {
      formError = (err as Error).message;
    } finally {
      busy = false;
    }
  }
  async function remove(id: string) {
    await del('/m/body/vaha/' + encodeURIComponent(id));
    await load();
  }

  const source = (p: Point) =>
    p.source === 'garmin-bridge' ? (p.origin === 'INDEX_SCALE' ? t('váha Garmin Index') : t('Garmin Connect')) : p.source === 'body' ? t('složení těla') : t('ručně');

  const shown = $derived.by(() => {
    if (!data) return [];
    const from = new Date(Date.now() - (range - 1) * 864e5).toISOString().slice(0, 10);
    return data.points.filter((p) => p.date >= from);
  });
  const last = $derived(data?.points.at(-1) ?? null);

  // graf: body vážení a čára průměru, osa x podle data (mezery bez vážení zůstanou vidět)
  let width = $state(600);
  let hover = $state<number | null>(null);
  const H = 200;
  const PAD = { top: 10, bottom: 22, left: 44, right: 8 };
  const plotW = $derived(Math.max(10, width - PAD.left - PAD.right));
  const plotH = H - PAD.top - PAD.bottom;
  const t0 = $derived(Date.now() - (range - 1) * 864e5);
  const xs = (d: string) => PAD.left + ((new Date(d + 'T12:00').getTime() - t0) / ((range - 1) * 864e5 || 1)) * plotW;
  const yr = $derived.by(() => {
    const v = shown.flatMap((p) => [p.kg, p.avg7 ?? p.kg]);
    if (!v.length) return { lo: 0, hi: 1 };
    let lo = Math.min(...v);
    let hi = Math.max(...v);
    if (hi - lo < 1) [lo, hi] = [lo - 0.5, hi + 0.5];
    return { lo: lo - 0.2, hi: hi + 0.2 };
  });
  const ys = (v: number) => PAD.top + (1 - (v - yr.lo) / (yr.hi - yr.lo)) * plotH;
  const ticks = $derived.by(() => {
    const step = yr.hi - yr.lo > 6 ? 2 : yr.hi - yr.lo > 3 ? 1 : 0.5;
    const out: number[] = [];
    for (let v = Math.ceil(yr.lo / step) * step; v <= yr.hi; v += step) out.push(+v.toFixed(1));
    return out;
  });
  const avgPath = $derived(
    shown
      .filter((p) => p.avg7 != null)
      .map((p, i) => `${i ? 'L' : 'M'}${xs(p.date).toFixed(1)},${ys(p.avg7!).toFixed(1)}`)
      .join(''),
  );
  const xTicks = $derived(shown.length ? [shown[0], shown[Math.floor(shown.length / 2)], shown[shown.length - 1]].filter((p, i, a) => a.indexOf(p) === i) : []);
  const tip = $derived(hover != null ? (shown[hover] ?? null) : null);
  function move(e: PointerEvent) {
    const r = (e.currentTarget as SVGElement).getBoundingClientRect();
    const x = e.clientX - r.left;
    let best: number | null = null;
    let dist = Infinity;
    shown.forEach((p, i) => {
      const d = Math.abs(xs(p.date) - x);
      if (d < dist) [best, dist] = [i, d];
    });
    hover = dist < 40 ? best : null;
  }
</script>

<Card title={t('Váha')} sub={data ? tn('{n} vážení', '{n} vážení', data.count) : ''}>
  {#if error}
    <Notice tone="bad">{error}</Notice>
  {:else if data && !data.points.length}
    <p class="muted">{t('Zatím žádné vážení. Zapiš ho níž, nebo ho stáhne job „Vážení z Garminu“ (váha Index, ruční zápis v Garmin Connect).')}</p>
  {:else if data && last}
    <div class="head">
      <div><span class="label">{t('Poslední')}</span><b class="num">{num(last.kg, 1)} kg</b><small class="muted">{dm(last.date)} · {source(last)}</small></div>
      {#if last.avg7 != null}<div><span class="label">{t('7denní průměr')}</span><b class="num">{num(last.avg7, 1)} kg</b></div>{/if}
      <Segmented label={t('Období')} bind:value={range} options={[{ value: 7, label: t('týden') }, { value: 90, label: t('3 měsíce') }, { value: 365, label: t('rok') }]} />
    </div>
    <div class="chart" bind:clientWidth={width}>
      <svg {width} height={H} role="img" aria-label={t('Váha a 7denní průměr')} onpointermove={move} onpointerleave={() => (hover = null)}>
        {#each ticks as v (v)}
          <line x1={PAD.left} x2={width - PAD.right} y1={ys(v)} y2={ys(v)} class="grid" />
          <text x={PAD.left - 6} y={ys(v) + 4} text-anchor="end" class="ax">{num(v, 1)}</text>
        {/each}
        {#each xTicks as p, i (p.date)}<text x={xs(p.date)} y={H - 6} text-anchor={i === 0 ? 'start' : i === xTicks.length - 1 ? 'end' : 'middle'} class="ax">{dm(p.date)}</text>{/each}
        <path d={avgPath} class="avg" />
        {#each shown as p, i (p.date)}
          <circle cx={xs(p.date)} cy={ys(p.kg)} r={hover === i ? 5 : 3.5} class={['dot', p.source === 'garmin-bridge' ? 'g' : p.source === 'body' ? 'b' : 'm']} />
        {/each}
      </svg>
      {#if tip}
        <div class="tip" style:left={`${Math.min(Math.max(xs(tip.date), 80), width - 80)}px`}>
          <b>{dm(tip.date)}{tip.time ? ' ' + tip.time : ''}</b><br />{num(tip.kg, 1)} kg · {source(tip)}{#if tip.avg7 != null}<br /><span class="muted">{t('průměr {kg} kg', { kg: num(tip.avg7, 1) })}</span>{/if}
        </div>
      {/if}
    </div>
    <ul class="legend">
      <li><i class="dot g"></i>{t('Garmin')}</li>
      <li><i class="dot m"></i>{t('ručně')}</li>
      <li><i class="dot b"></i>{t('složení těla')}</li>
      <li><i class="line"></i>{t('7denní průměr')}</li>
    </ul>
    <ul class="list">
      {#each [...data.points].reverse().slice(0, 5) as p (p.id)}
        <li>
          <span>{dm(p.date)}{p.time ? ' ' + p.time : ''}</span><b class="num">{num(p.kg, 1)} kg</b><Badge>{source(p)}</Badge>
          {#if data.can_write && p.source === 'manual'}<Button size="sm" variant="ghost" icon="trash-2" label={t('Smazat')} onclick={() => remove(p.id)} />{/if}
        </li>
      {/each}
    </ul>
  {/if}
  {#if data?.can_write}
    <form class="quick" onsubmit={save}>
      <Field label={t('Datum')}><input class="input" type="date" bind:value={f.date} max={today} required /></Field>
      <Field label={t('Váha (kg)')} error={formError}><input class="input" type="text" inputmode="decimal" bind:value={f.kg} placeholder="75,4" required /></Field>
      <Button type="submit" variant="primary" {busy}>{t('Zapsat vážení')}</Button>
    </form>
  {/if}
</Card>

<style>
  .head {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-end;
    gap: var(--sp-3) var(--sp-5, 24px);
    margin-bottom: var(--sp-3);
  }
  .head > div {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .head b {
    font-size: var(--fs-lg);
  }
  .label {
    font-size: var(--fs-xs, 12px);
    color: var(--text-2);
    text-transform: uppercase;
    letter-spacing: 0.04em;
  }
  .chart {
    position: relative;
  }
  svg {
    display: block;
    touch-action: pan-y;
  }
  .grid {
    stroke: var(--line);
  }
  .ax {
    font-size: 11px;
    fill: var(--text-2);
  }
  .avg {
    fill: none;
    stroke: var(--text);
    stroke-width: 2;
    opacity: 0.7;
  }
  .dot {
    stroke: var(--surface);
    stroke-width: 2;
  }
  .dot.g {
    fill: var(--cat-1);
    background: var(--cat-1);
  }
  .dot.m {
    fill: var(--cat-2);
    background: var(--cat-2);
  }
  .dot.b {
    fill: var(--cat-3);
    background: var(--cat-3);
  }
  .tip {
    position: absolute;
    top: 0;
    transform: translateX(-50%);
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--r-sm);
    padding: 6px 8px;
    font-size: var(--fs-sm);
    pointer-events: none;
    white-space: nowrap;
    box-shadow: 0 2px 8px rgb(0 0 0 / 0.08);
  }
  .legend {
    list-style: none;
    display: flex;
    flex-wrap: wrap;
    gap: var(--sp-3);
    padding: 0;
    margin: var(--sp-2) 0 0;
    font-size: var(--fs-sm);
    color: var(--text-2);
  }
  .legend i {
    display: inline-block;
    width: 10px;
    height: 10px;
    border-radius: 50%;
    margin-right: 6px;
    vertical-align: -1px;
  }
  .legend i.line {
    width: 16px;
    height: 2px;
    border-radius: 0;
    background: var(--text);
    opacity: 0.7;
    vertical-align: 3px;
  }
  .list {
    list-style: none;
    padding: 0;
    margin: var(--sp-4) 0 0;
    font-size: var(--fs-sm);
  }
  .list li {
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    padding: 6px 0;
    border-top: 1px solid var(--line);
  }
  .list span {
    min-width: 90px;
    color: var(--text-2);
  }
  .quick {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-end;
    gap: var(--sp-3);
    margin-top: var(--sp-4);
  }
</style>
