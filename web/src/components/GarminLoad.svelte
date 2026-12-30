<script lang="ts" module>
  type Range = [number | null, number | null];
  export type Garmin = {
    date: string;
    acute: number | null;
    chronic: number | null;
    aer_low: number | null;
    aer_high: number | null;
    anaer: number | null;
    vo2max: number | null;
    status: { status_phrase: string | null; balance_phrase: string | null; acwr: number | null; targets: { aer_low: Range; aer_high: Range; anaer: Range } } | null;
  };
  export type Stages = { deep: number; rem: number; light: number; awake: number; nights: number };

</script>

<script lang="ts">
  // Zátěž podle Garminu (#247): stav tréninku, akutní/chronická zátěž a měsíční zátěž podle zaměření proti
  // cílovým pásmům (jako „Training Load Focus“ v Garmin Connect), VO2max a fáze spánku za 7 dní.
  import { Card } from '../lib/ui';
  import { t, tn } from '../lib/i18n.svelte';
  import { num } from '../lib/format';

  let { garmin, stages }: { garmin: Garmin | null; stages: Stages | null } = $props();

  // fráze Garminu (např. PRODUCTIVE_1) → stav; číslo na konci je jen varianta textu
  function statusLabel(p: string | null | undefined): string | null {
    if (!p) return null;
    const k = p.replace(/_\d+$/, '');
    const m: Record<string, string> = {
      PRODUCTIVE: t('Produktivní'),
      MAINTAINING: t('Udržovací'),
      RECOVERY: t('Zotavení'),
      UNPRODUCTIVE: t('Neproduktivní'),
      DETRAINING: t('Ztráta kondice'),
      OVERREACHING: t('Přetěžování'),
      PEAKING: t('Vrchol formy'),
      STRAINED: t('Vyčerpání'),
      NO_STATUS: t('Bez stavu'),
    };
    return Object.entries(m).find(([key]) => k.startsWith(key))?.[1] ?? null;
  }
  function balanceLabel(p: string | null | undefined): string | null {
    if (!p) return null;
    if (p.startsWith('BALANCED')) return t('Vyvážená zátěž');
    const what = p.includes('ANAEROBIC') ? t('anaerobní') : p.includes('AEROBIC_HIGH') ? t('vysoká aerobní') : p.includes('AEROBIC_LOW') ? t('nízká aerobní') : null;
    if (!what) return null;
    if (p.includes('SHORTAGE')) return t('Chybí zátěž: {co}', { co: what });
    if (p.includes('FOCUS')) return t('Zaměření: {co}', { co: what });
    return null;
  }

  const rows = $derived(
    garmin
      ? [
          { key: 'aer_low', label: t('Nízká aerobní'), v: garmin.aer_low, r: garmin.status?.targets.aer_low, c: 'var(--cat-1)' },
          { key: 'aer_high', label: t('Vysoká aerobní'), v: garmin.aer_high, r: garmin.status?.targets.aer_high, c: 'var(--cat-2)' },
          { key: 'anaer', label: t('Anaerobní'), v: garmin.anaer, r: garmin.status?.targets.anaer, c: 'var(--cat-3)' },
        ].filter((x) => x.v != null)
      : [],
  );
  const scale = $derived(Math.max(1, ...rows.flatMap((x) => [x.v ?? 0, x.r?.[1] ?? 0])) * 1.1);
  const pct = (v: number) => `${(v / scale) * 100}%`;
  const verdict = (v: number, r?: Range) =>
    !r || r[0] == null || r[1] == null ? '' : v < r[0] ? t('pod cílem') : v > r[1] ? t('nad cílem') : t('v cíli');

  const stageRows = $derived(
    stages
      ? [
          { k: 'deep', l: t('Hluboký'), v: stages.deep, c: 'var(--cat-7)' },
          { k: 'rem', l: t('REM'), v: stages.rem, c: 'var(--cat-1)' },
          { k: 'light', l: t('Lehký'), v: stages.light, c: 'var(--cat-5)' },
          { k: 'awake', l: t('Bdění'), v: stages.awake, c: 'var(--line-strong, var(--text-3))' },
        ]
      : [],
  );
  const total = $derived(stageRows.reduce((s, x) => s + x.v, 0) || 1);
</script>

<div class="grid">
  {#if garmin}
    <Card title={t('Zátěž podle Garminu')} sub={t('Stav k {den}', { den: new Date(garmin.date).toLocaleDateString() })}>
      <div class="head">
        {#if statusLabel(garmin.status?.status_phrase)}<div><span class="label">{t('Stav tréninku')}</span><b>{statusLabel(garmin.status?.status_phrase)}</b></div>{/if}
        {#if garmin.acute != null}<div><span class="label">{t('Akutní / chronická')}</span><b class="num">{num(garmin.acute)} / {num(garmin.chronic)}</b></div>{/if}
        {#if garmin.vo2max != null}<div><span class="label">VO2max</span><b class="num">{num(garmin.vo2max, 1)}</b></div>{/if}
      </div>
      {#if rows.length}
        <p class="sub">{t('Zátěž za 4 týdny podle zaměření')}{#if balanceLabel(garmin.status?.balance_phrase)} · <b>{balanceLabel(garmin.status?.balance_phrase)}</b>{/if}</p>
        <ul class="bars">
          {#each rows as r (r.key)}
            <li>
              <div class="bhead"><span>{r.label}</span><span class="num">{num(r.v)}{#if r.r?.[0] != null && r.r?.[1] != null}<small class="muted"> · {t('cíl {od}–{do}', { od: num(r.r[0]), do: num(r.r[1]) })} · {verdict(r.v!, r.r)}</small>{/if}</span></div>
              <div class="track" aria-hidden="true">
                {#if r.r?.[0] != null && r.r?.[1] != null}<span class="band" style:left={pct(r.r[0])} style:width={pct(r.r[1] - r.r[0])}></span>{/if}
                <span class="fill" style:width={pct(r.v!)} style:background={r.c}></span>
              </div>
            </li>
          {/each}
        </ul>
        <p class="muted small">{t('Šedé pásmo je cíl Garminu pro tvou kondici.')}</p>
      {/if}
    </Card>
  {/if}
  {#if stages}
    <Card title={t('Fáze spánku')} sub={tn('Průměr za {n} noc', 'Průměr za {n} noci', stages.nights)}>
      <div class="stack" role="img" aria-label={stageRows.map((s) => `${s.l} ${num(s.v, 1)} h`).join(', ')}>
        {#each stageRows as s (s.k)}{#if s.v > 0}<span style:width={`${(s.v / total) * 100}%`} style:background={s.c}></span>{/if}{/each}
      </div>
      <ul class="legend">
        {#each stageRows as s (s.k)}
          <li><i style:background={s.c}></i>{s.l} <b class="num">{num(s.v, 1)} h</b> <small class="muted">{Math.round((s.v / total) * 100)} %</small></li>
        {/each}
      </ul>
    </Card>
  {/if}
</div>

<style>
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(300px, 1fr));
    gap: var(--gap);
    margin-bottom: var(--gap);
  }
  .head {
    display: flex;
    flex-wrap: wrap;
    gap: var(--sp-2) var(--sp-5, 24px);
  }
  .head div {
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
  .sub {
    margin: var(--sp-4) 0 var(--sp-2);
    font-size: var(--fs-sm);
    color: var(--text-2);
  }
  .bars {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
  }
  .bhead {
    display: flex;
    justify-content: space-between;
    gap: var(--sp-2);
    font-size: var(--fs-sm);
    margin-bottom: 4px;
    flex-wrap: wrap;
  }
  .track {
    position: relative;
    height: 10px;
    border-radius: 999px;
    background: var(--surface-3);
    overflow: hidden;
  }
  .band {
    position: absolute;
    top: 0;
    bottom: 0;
    background: color-mix(in srgb, var(--text-2) 22%, transparent);
  }
  .fill {
    position: absolute;
    left: 0;
    top: 2px;
    bottom: 2px;
    border-radius: 999px;
  }
  .small {
    font-size: var(--fs-sm);
    margin: var(--sp-2) 0 0;
  }
  .stack {
    display: flex;
    gap: 2px;
    height: 16px;
    border-radius: 4px;
    overflow: hidden;
  }
  .stack span {
    display: block;
    height: 100%;
  }
  .legend {
    list-style: none;
    padding: 0;
    margin: var(--sp-3) 0 0;
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: var(--sp-2);
    font-size: var(--fs-sm);
  }
  .legend i {
    display: inline-block;
    width: 10px;
    height: 10px;
    border-radius: 3px;
    margin-right: 6px;
  }
</style>
