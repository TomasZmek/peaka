<script lang="ts">
  // Náklady po měsících (#255): skládané sloupce po kategoriích (stálé barvy --cat-N), nebo průběh roku
  // (součet od ledna) proti loňsku čárkovaně. Najetí ukáže měsíc, částky kategorií a součet.
  import { t } from '../lib/i18n.svelte';
  type Cat = { key: string; label: string; slot: number; months: number[] };
  let {
    cats,
    prev,
    months,
    mode = 'stack',
    upto = 12,
    focus = '',
    fmt,
    label,
    height = 220,
  }: {
    cats: Cat[];
    prev: number[];
    months: string[];
    mode?: 'stack' | 'cumulative';
    /** u letoška: kolik měsíců už proběhlo (čára letoška končí tady) */
    upto?: number;
    /** zvýrazněná kategorie (filtr), ostatní ztlumené */
    focus?: string;
    fmt: (v: number) => string;
    label: string;
    height?: number;
  } = $props();

  let width = $state(600);
  let hover = $state<number | null>(null);
  const PAD = { top: 10, bottom: 22, left: 52, right: 8 };
  const plotW = $derived(Math.max(10, width - PAD.left - PAD.right));
  const plotH = $derived(height - PAD.top - PAD.bottom);
  const totals = $derived(months.map((_, i) => cats.reduce((s, c) => s + (c.months[i] || 0), 0)));
  const cum = (xs: number[]) => xs.reduce<number[]>((a, v, i) => (a.push((a[i - 1] ?? 0) + v), a), []);
  const curCum = $derived(cum(totals));
  const prevCum = $derived(cum(prev));
  const hi = $derived.by(() => {
    const m = mode === 'stack' ? Math.max(...totals, 0) : Math.max(...curCum.slice(0, upto), ...prevCum, 0);
    return m > 0 ? m : 1;
  });
  // kulaté hodnoty osy (asi 3–4 čáry)
  const grid = $derived.by(() => {
    const mag = 10 ** Math.floor(Math.log10(hi / 3));
    const step = [1, 2, 2.5, 5, 10].map((m) => m * mag).find((s) => hi / s <= 4) ?? 10 * mag;
    const out: number[] = [];
    for (let v = 0; v <= hi + 1e-9; v += step) out.push(+v.toFixed(6));
    return out;
  });
  const top = $derived(Math.max(hi, grid[grid.length - 1] ?? hi));
  const slot = $derived(plotW / months.length);
  const px = (i: number) => PAD.left + (i + 0.5) * slot;
  const py = (v: number) => PAD.top + (1 - v / top) * plotH;
  const barW = $derived(Math.max(4, Math.min(32, slot * 0.62)));
  const line = (ys: number[]) => ys.map((y, i) => (i ? 'L' : 'M') + px(i).toFixed(1) + ' ' + py(y).toFixed(1)).join('');
  // segmenty sloupce odspodu v pevném pořadí kategorií; 2px mezera mezi nimi
  const stacks = $derived(
    months.map((_, i) => {
      let base = 0;
      return cats
        .filter((c) => (c.months[i] || 0) > 0)
        .map((c) => {
          const v = c.months[i];
          const y0 = py(base);
          base += v;
          return { c, v, y: py(base), h: Math.max(1, y0 - py(base) - 2) };
        });
    }),
  );
  function onmove(e: PointerEvent) {
    const r = (e.currentTarget as SVGElement).getBoundingClientRect();
    const i = Math.floor((e.clientX - r.left - PAD.left) / slot);
    hover = i >= 0 && i < months.length ? i : null;
  }
</script>

<div class="wrap" bind:clientWidth={width}>
  <svg {width} {height} role="img" aria-label={label} onpointermove={onmove} onpointerleave={() => (hover = null)}>
    {#each grid as g (g)}
      <line class="grid" x1={PAD.left} x2={width - PAD.right} y1={py(g)} y2={py(g)} />
      <text class="axis" x={PAD.left - 6} y={py(g) + 4} text-anchor="end">{fmt(g)}</text>
    {/each}
    {#if hover != null}<rect class="hover" x={PAD.left + hover * slot} y={PAD.top} width={slot} height={plotH} />{/if}
    {#if mode === 'stack'}
      {#each stacks as st, i (i)}
        {#each st as s, j (s.c.key)}
          <rect
            x={px(i) - barW / 2}
            y={s.y}
            width={barW}
            height={s.h}
            rx={j === st.length - 1 ? 4 : 0}
            fill="var(--cat-{s.c.slot + 1})"
            opacity={!focus || focus === s.c.key ? 1 : 0.25}
          />
        {/each}
      {/each}
    {:else}
      <path d={line(prevCum)} class="prev" />
      <path d={line(curCum.slice(0, upto))} class="cur" />
      {#if upto > 0}<circle cx={px(upto - 1)} cy={py(curCum[upto - 1])} r="4" class="dot" />{/if}
    {/if}
    {#each months as m, i (i)}
      {#if slot > 26 || i % 2 === 0}<text class="axis" x={px(i)} y={height - 6} text-anchor="middle">{m}</text>{/if}
    {/each}
  </svg>
  {#if hover != null}
    <div class="tip" style:left="{Math.min(Math.max(px(hover), 90), width - 90)}px">
      <b>{months[hover]}</b>
      {#if mode === 'stack'}
        {#each stacks[hover].slice().reverse() as s (s.c.key)}
          <span class="row"><i style:background="var(--cat-{s.c.slot + 1})"></i>{s.c.label}<b>{fmt(s.v)}</b></span>
        {/each}
        <span class="row sum">{t('Celkem')}<b>{fmt(totals[hover])}</b></span>
      {:else}
        <span class="row"><i class="cur-key"></i>{t('Letos od ledna')}<b>{hover < upto ? fmt(curCum[hover]) : '–'}</b></span>
        <span class="row"><i class="prev-key"></i>{t('Loni od ledna')}<b>{fmt(prevCum[hover])}</b></span>
      {/if}
    </div>
  {/if}
</div>

<style>
  .wrap {
    position: relative;
    min-width: 0;
  }
  svg {
    display: block;
    max-width: 100%;
    touch-action: pan-y;
  }
  .grid {
    stroke: var(--chart-grid);
  }
  .axis {
    fill: var(--chart-text);
    font-size: var(--fs-2xs);
  }
  .hover {
    fill: var(--chart-grid);
    opacity: 0.6;
  }
  .cur,
  .prev {
    fill: none;
    stroke-width: 2;
    stroke-linejoin: round;
    stroke-linecap: round;
  }
  .cur {
    stroke: var(--accent);
  }
  .prev {
    stroke: var(--chart-text);
    stroke-dasharray: 4 4;
  }
  .dot {
    fill: var(--accent);
    stroke: var(--surface);
    stroke-width: 2;
  }
  .tip {
    position: absolute;
    top: 0;
    transform: translateX(-50%);
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 170px;
    padding: 8px 10px;
    border: 1px solid var(--line);
    border-radius: var(--radius-sm);
    background: var(--surface);
    box-shadow: var(--shadow);
    font-size: var(--fs-xs);
    pointer-events: none;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--text-2);
  }
  .row b {
    margin-left: auto;
    color: var(--text);
    font-family: var(--font-num);
  }
  .row.sum {
    border-top: 1px solid var(--line-soft);
    padding-top: 3px;
  }
  .row i {
    width: 10px;
    height: 10px;
    border-radius: 3px;
    flex: none;
  }
  .cur-key {
    background: var(--accent);
  }
  .prev-key {
    background: repeating-linear-gradient(90deg, var(--chart-text) 0 3px, transparent 3px 5px);
  }
</style>
