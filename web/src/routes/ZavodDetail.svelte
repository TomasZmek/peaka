<script lang="ts">
  // Detail závodu (#252): předpověď času z více zdrojů, srovnání s cílem, připravenost z tréninku,
  // doporučené tempo s mezičasy a po závodě přesnost předpovědí. Data počítá modul race-prep.
  import { Badge, Button, Card, Empty, Notice, PageHeader, Segmented, Skeleton, Stat } from '../lib/ui';
  import { locale, t, tc, tn, ts } from '../lib/i18n.svelte';
  import { get, ApiError } from '../lib/api';
  import { num, clock, dm } from '../lib/format';
  import Icon from '../components/Icon.svelte';
  import TrendChart from '../components/TrendChart.svelte';

  type Basis = { date: string | null; name: string | null; distance_m: number; time_s: number | null; segment: boolean };
  type Prediction = { source: 'garmin' | 'riegel' | 'vdot' | 'coach'; time_s: number; pace: number; basis: Basis | null; trend_s: number | null; volume_pct: number | null };
  type Check = { key: string; value: number; low: number | null; high: number | null; tone: 'ok' | 'warn' | 'bad'; extra: number | null };
  type Split = { km: number; even_s: number; negative_s: number };
  type Detail = {
    race: { id: string; name: string; date: string; days: number; distance_m: number | null; goal_s: number | null; goal_pace: number | null; note: string; kind: string | null };
    asof: string;
    predictions: Prediction[];
    range: { optimistic_s: number; realistic_s: number; spread_pct: number | null } | null;
    verdict: { level: 'on_track' | 'ambitious' | 'out_of_reach'; diff_pct: number } | null;
    checks: Check[];
    plan: { realistic_s: number; ambitious_s: number; target_s: number; adjusted_s: number | null; splits: Split[] } | null;
    outcome: { time_s: number; pace: number; vs_goal_s: number | null; errors: [string, number][]; best: string | null } | null;
    weeks: [string, number][];
  };

  let { params }: { params: { id: string } } = $props();
  let d = $state<Detail | null>(null);
  let error = $state('');
  let missing = $state(false);
  // znovu při přechodu na jiný závod (stránka zůstává stejná)
  $effect(() => {
    const id = params.id;
    d = null;
    missing = false;
    error = '';
    get<Detail>('/m/race-prep/zavod/' + encodeURIComponent(id)).then(
      (r) => {
        if (id === params.id) d = r;
      },
      (e: ApiError) => {
        if (e.status === 404) missing = true;
        else error = e.message;
      },
    );
  });

  const km = (m: number) => num(m / 1000, Math.abs(m / 1000 - Math.round(m / 1000)) < 0.05 ? 0 : 1);
  const longDate = (iso: string) => new Date(iso + 'T12:00:00').toLocaleDateString(locale(), { weekday: 'short', day: 'numeric', month: 'long', year: 'numeric' });
  const perKm = (s: number, m: number) => clock(s / (m / 1000)) + ' /km';
  const signed = (v: number, digits = 1) => (v > 0 ? '+' : v < 0 ? '−' : '') + num(Math.abs(v), digits);
  const signedClock = (s: number) => (s > 0 ? '+' : s < 0 ? '−' : '') + clock(Math.abs(s));

  const sourceLabel: Record<string, string> = {
    garmin: t('Garmin'),
    riegel: t('Z tvých výkonů (Riegel)'),
    vdot: t('Z VO2max (VDOT)'),
    coach: t('Tempo od trenérky'),
  };

  function basisText(p: Prediction): string {
    const parts: string[] = [];
    const b = p.basis;
    if (b && p.source === 'garmin') parts.push(t('přepočteno z předpovědi na {km} km ({cas})', { km: km(b.distance_m), cas: clock(b.time_s) }));
    if (b && p.source === 'riegel') {
      const what = { km: km(b.distance_m), cas: clock(b.time_s), nazev: b.name ?? '', datum: b.date ? dm(b.date) : '' };
      parts.push(b.segment ? t('úsek {km} km za {cas} z běhu {nazev} ({datum})', what) : t('běh {nazev} ({datum}): {km} km za {cas}', what));
    }
    if (p.source === 'vdot') parts.push(t('Garminův VO2max bývá vyšší než VDOT ze závodů, odhad je spíš optimistický'));
    if (p.source === 'coach') parts.push(t('tempo z dotazníku trenérky'));
    if (p.volume_pct) parts.push(t('+{p} % za objem pod 60 km týdně', { p: num(p.volume_pct, 1) }));
    if (p.trend_s) parts.push(p.trend_s < 0 ? t('za 4 týdny rychlejší o {cas}', { cas: clock(-p.trend_s) }) : t('za 4 týdny pomalejší o {cas}', { cas: clock(p.trend_s) }));
    return parts.join(' · ');
  }

  // osa porovnání předpovědí: od nejrychlejší po nejpomalejší (s cílem a výsledkem), s okrajem
  const axis = $derived.by(() => {
    if (!d || !d.predictions.length) return null;
    const v = d.predictions.map((p) => p.time_s);
    if (d.race.goal_s) v.push(d.race.goal_s);
    if (d.outcome) v.push(d.outcome.time_s);
    const lo = Math.min(...v), hi = Math.max(...v);
    const pad = Math.max((hi - lo) * 0.12, lo * 0.01);
    return { lo: lo - pad, hi: hi + pad };
  });
  const pos = (s: number) => (axis ? ((s - axis.lo) / (axis.hi - axis.lo)) * 100 : 0);

  const verdictInfo = $derived.by(() => {
    if (!d?.verdict) return null;
    const p = num(Math.abs(d.verdict.diff_pct), 1);
    switch (d.verdict.level) {
      case 'on_track':
        return {
          tone: 'ok' as const,
          icon: 'circle-check',
          label: t('Na cestě'),
          reason: Math.abs(d.verdict.diff_pct) < 1 ? t('Cíl odpovídá realistickému odhadu.') : t('Cíl je o {p} % pomalejší než realistický odhad, máš rezervu.', { p }),
        };
      case 'ambitious':
        return { tone: 'warn' as const, icon: 'triangle-alert', label: t('Ambiciózní'), reason: t('Cíl je o {p} % rychlejší než realistický odhad, ale v rozsahu předpovědí.', { p }) };
      default:
        return { tone: 'bad' as const, icon: 'circle-x', label: t('Zatím mimo dosah'), reason: t('Cíl je o {p} % rychlejší než realistický odhad a rychlejší i než nejoptimističtější předpověď.', { p }) };
    }
  });

  const agreement = $derived.by(() => {
    const s = d?.range?.spread_pct;
    if (s == null) return '';
    const p = num(s, 1);
    return s < 3 ? t('Zdroje se shodují (rozptyl {p} %).', { p }) : s < 7 ? t('Zdroje se mírně liší (rozptyl {p} %).', { p }) : t('Zdroje se výrazně liší (rozptyl {p} %), odhad je nejistý.', { p });
  });

  const toneIcon = { ok: 'circle-check', warn: 'triangle-alert', bad: 'circle-x' };
  const toneLabel = $derived({ ok: t('v pořádku'), warn: t('pozor'), bad: t('slabé místo') });

  function checkRow(c: Check): { label: string; value: string; band: string; note: string } {
    const lo = c.low == null ? '' : num(c.low, c.low % 1 ? 1 : 0);
    const hi = c.high == null ? '' : num(c.high, c.high % 1 ? 1 : 0);
    switch (c.key) {
      case 'weekly_km':
        return { label: t('Týdenní objem'), value: t('{v} km týdně', { v: num(c.value, 1) }), band: t('doporučeno {lo}–{hi} km', { lo, hi }), note: c.extra == null ? '' : t('kolísání mezi týdny {p} %', { p: num(c.extra) }) };
      case 'longest_km':
        return { label: t('Nejdelší běh'), value: `${num(c.value, 1)} km`, band: t('doporučeno {lo}–{hi} km', { lo, hi }), note: '' };
      case 'long_runs':
        return { label: t('Dlouhé běhy'), value: String(c.value), band: t('doporučeno aspoň {lo}', { lo }), note: t('běhy od {km} km za 8 týdnů', { km: num(c.extra ?? 0, 1) }) };
      case 'goal_pace_km':
        return { label: t('Kilometry v cílovém tempu'), value: `${num(c.value, 1)} km`, band: t('doporučeno aspoň {lo} km', { lo }), note: tn('{n} tempový nebo intervalový trénink', '{n} tempové nebo intervalové tréninky', c.extra ?? 0, { n: c.extra ?? 0 }) };
      case 'plan':
        return { label: t('Plnění plánu'), value: `${num(c.value)} %`, band: t('doporučeno aspoň {lo} %', { lo }), note: tn('{n} vynechaný trénink', '{n} vynechané tréninky', c.extra ?? 0, { n: c.extra ?? 0 }) };
      case 'acwr':
        return { label: t('Poměr akutní a chronické zátěže'), value: num(c.value, 2), band: t('doporučeno {lo}–{hi}', { lo, hi }), note: c.extra ? t('ze zátěže Garminu') : t('z kilometrů: 7 dní proti průměru 4 týdnů') };
      case 'taper':
        return { label: t('Ladění formy před závodem'), value: t('objem {p} %', { p: signed(-c.value, 0) }), band: t('doporučeno pokles o {lo}–{hi} % za posledních 7 dní', { lo, hi }), note: t('poslední týden proti průměru týdnů 3–8 před závodem') };
      case 'hrv':
        return { label: t('HRV'), value: `${signed(c.value)} %`, band: t('doporučeno nejvýš {lo} %', { lo: signed(c.low ?? -5, 0) }), note: t('7 dní proti 4 týdnům předtím, teď {n} ms', { n: num(c.extra) }) };
      case 'rhr':
        return { label: t('Klidový tep'), value: t('{v} tepů', { v: signed(c.value) }), band: t('doporučeno nejvýš +{hi}', { hi }), note: t('7 dní proti 4 týdnům předtím, teď {n} bpm', { n: num(c.extra) }) };
      case 'sleep':
        return { label: t('Spánek'), value: t('{v} h za noc', { v: num(c.value, 1) }), band: t('doporučeno aspoň {lo} h', { lo }), note: t('průměr posledních 7 nocí') };
      case 'tolerance':
        return { label: t('Běžecká tolerance (Garmin)'), value: `${num(c.value)} %`, band: t('doporučeno do {hi} %', { hi }), note: t('nárazová zátěž {n} proti tomu, co tělo snese', { n: num(c.extra) }) };
      default:
        return { label: c.key, value: num(c.value, 1), band: '', note: '' };
    }
  }

  let splitMode = $state<'even' | 'negative'>('even');
  let allSplits = $state(false);
  const shownSplits = $derived.by(() => {
    const s = d?.plan?.splits ?? [];
    const dist = d?.race.distance_m ?? 1;
    const target = d?.plan?.target_s ?? 0;
    const half = dist / 2000;
    const rows = s.map((x) => ({
      km: x.km,
      cum: splitMode === 'even' ? x.even_s : x.negative_s,
      pace: (splitMode === 'even' ? target : target * (x.km <= half ? 1.01 : 0.99)) / (dist / 1000),
    }));
    if (allSplits || rows.length <= 12) return rows;
    return rows.filter((x, i) => x.km % 5 === 0 || i === rows.length - 1 || (x.km >= half && x.km - 1 < half));
  });
  const predRows = $derived((d?.predictions ?? []).map((p) => ({ p, err: d?.outcome?.errors.find((e) => e[0] === p.source)?.[1] ?? null, basis: basisText(p) })));
  const checkRows = $derived((d?.checks ?? []).map((c) => ({ c, r: checkRow(c) })));
</script>

<PageHeader
  title={d?.race.name ?? t('Závod')}
  subtitle={d ? [longDate(d.race.date), d.race.distance_m ? km(d.race.distance_m) + ' km' : '', d.race.days >= 0 ? tn('za {n} den', 'za {n} dny', d.race.days, { n: d.race.days }) : t('proběhl')].filter(Boolean).join(' · ') : ''}
  back={{ href: '/app/zavody', label: t('Závody') }} />

{#if missing}
  <Notice tone="warn">{t('Závod nenalezen, nebo je vypnutý modul Příprava na závody.')}</Notice>
{:else if error}
  <Notice tone="bad">{t('Rozbor závodu nejde načíst: {chyba}', { chyba: error })}</Notice>
{:else if !d}
  <div aria-busy="true"><Skeleton height="320px" /></div>
{:else}
  {#if d.race.note}<p class="muted">{ts(d.race.note)}</p>{/if}

  {#if !d.race.distance_m}
    <Notice tone="info">{t('Závod nemá vzdálenost, předpověď ani připravenost nejde spočítat. Doplň ji v Garminu nebo závod zapiš znovu se vzdáleností.')}</Notice>
  {:else}
    <!-- souhrn: hodnocení cíle a realistický rozsah -->
    <div class="hero">
      {#if d.outcome}
        <Stat label={t('Výsledek')} value={clock(d.outcome.time_s)} note={clock(d.outcome.pace) + ' /km'} size="lg" highlight />
        {#if d.outcome.vs_goal_s != null}
          <Stat
            label={t('Proti cíli')}
            value={signedClock(d.outcome.vs_goal_s)}
            note={d.outcome.vs_goal_s <= 0 ? t('cíl splněn') : t('cíl nesplněn')}
            tone={d.outcome.vs_goal_s <= 0 ? 'ok' : 'warn'} />
        {/if}
      {/if}
      {#if d.range}
        <Stat label={t('Realistický odhad')} value={clock(d.range.realistic_s)} note={perKm(d.range.realistic_s, d.race.distance_m)} size={d.outcome ? 'md' : 'lg'} highlight={!d.outcome} />
        <Stat label={t('Optimisticky')} value={clock(d.range.optimistic_s)} note={perKm(d.range.optimistic_s, d.race.distance_m)} />
      {/if}
      {#if d.race.goal_s}
        <Stat label={tc('cílový čas', 'Cíl')} value={clock(d.race.goal_s)} note={perKm(d.race.goal_s, d.race.distance_m)} />
      {/if}
    </div>

    {#if verdictInfo && !d.outcome}
      <Card>
        <div class="verdict">
          <Badge tone={verdictInfo.tone} icon={verdictInfo.icon}>{verdictInfo.label}</Badge>
          <p>{verdictInfo.reason}</p>
        </div>
        {#if d.plan?.adjusted_s}
          <p class="adjust">
            {t('Navržený cíl podle dat: {cas} ({tempo}).', { cas: clock(d.plan.adjusted_s), tempo: perKm(d.plan.adjusted_s, d.race.distance_m) })}
          </p>
        {/if}
      </Card>
    {:else if !d.race.goal_s && d.range && !d.outcome}
      <Notice tone="info">{t('Závod nemá cílový čas. Doporučení vychází z realistického odhadu.')}</Notice>
    {/if}

    <!-- předpovědi vedle sebe -->
    <Card title={t('Předpověď času')} sub={d.outcome ? t('Spočítáno z dat do dne před závodem.') : agreement}>
      {#if d.predictions.length && axis}
        <ul class="preds">
          {#each predRows as { p, err, basis } (p.source)}
            <li>
              <div class="ptop">
                <span class="src">{sourceLabel[p.source] ?? p.source}{#if d.outcome?.best === p.source} <Badge tone="ok" icon="check">{t('nejpřesnější')}</Badge>{/if}</span>
                <span class="ptime"><b>{clock(p.time_s)}</b> <span class="muted">{clock(p.pace)} /km</span>{#if err != null} <span class="muted">· {t('odchylka {p} %', { p: signed(err) })}</span>{/if}</span>
              </div>
              <div class="track" aria-hidden="true">
                {#if d.race.goal_s}<span class="goal" style:left={pos(d.race.goal_s) + '%'}></span>{/if}
                {#if d.outcome}<span class="result" style:left={pos(d.outcome.time_s) + '%'}></span>{/if}
                <span class="dot" style:left={pos(p.time_s) + '%'}></span>
              </div>
              {#if basis}<p class="muted small">{basis}</p>{/if}
            </li>
          {/each}
        </ul>
        <p class="legend muted small">
          <span><i class="lg dot"></i>{t('předpověď')}</span>
          {#if d.race.goal_s}<span><i class="lg goal"></i>{t('cíl {cas}', { cas: clock(d.race.goal_s) })}</span>{/if}
          {#if d.outcome}<span><i class="lg result"></i>{t('výsledek {cas}', { cas: clock(d.outcome.time_s) })}</span>{/if}
          <span>{t('vlevo rychleji')}</span>
        </p>
      {:else}
        <Empty compact icon="trending-up" title={t('Na předpověď zatím nejsou data.')}>{t('Stačí běh delší než čtvrtina závodu za poslední 3 měsíce, VO2max nebo předpověď z Garminu.')}</Empty>
      {/if}
    </Card>

    <!-- doporučení a mezičasy -->
    {#if d.plan && !d.outcome}
      <Card title={t('Doporučené tempo')} sub={t('Mezičasy pro {cas}: rovnoměrně, nebo první polovinu o 1 % pomaleji a druhou o 1 % rychleji.', { cas: clock(d.plan.target_s) })}>
        <div class="grid2">
          <Stat plain label={t('Realisticky')} value={clock(d.plan.realistic_s)} note={perKm(d.plan.realistic_s, d.race.distance_m)} />
          <Stat plain label={t('Ambiciózně')} value={clock(d.plan.ambitious_s)} note={perKm(d.plan.ambitious_s, d.race.distance_m)} />
        </div>
        <div class="splitbar">
          <Segmented
            label={t('Rozložení tempa')}
            bind:value={splitMode}
            options={[
              { value: 'even', label: t('Rovnoměrně') },
              { value: 'negative', label: t('Negative split') },
            ]} />
          {#if d.plan.splits.length > 12}
            <Button size="sm" variant="ghost" onclick={() => (allSplits = !allSplits)}>{allSplits ? t('Jen hlavní body') : t('Všechny kilometry')}</Button>
          {/if}
        </div>
        <div class="scroll">
          <table class="splits">
            <thead><tr><th class="num">{t('km')}</th><th class="num">{t('Mezičas')}</th><th class="num">{t('Tempo')}</th></tr></thead>
            <tbody>
              {#each shownSplits as s (s.km)}
                <tr>
                  <td class="num">{num(s.km, s.km % 1 ? 1 : 0)}</td>
                  <td class="num"><b>{clock(s.cum)}</b></td>
                  <td class="num muted">{clock(s.pace)}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      </Card>
    {/if}

    <!-- připravenost z tréninku -->
    {#if d.checks.length}
      <Card title={t('Připravenost z tréninku')} sub={t('Posledních 8 týdnů (do {datum}), pásma jsou orientační pro tuto distanci.', { datum: dm(d.asof) })}>
        <ul class="checks">
          {#each checkRows as { c, r } (c.key)}
            <li class={c.tone}>
              <span class="ic" title={toneLabel[c.tone]}><Icon name={toneIcon[c.tone]} size={18} /><span class="sr">{toneLabel[c.tone]}</span></span>
              <div class="ctext">
                <div class="crow"><b>{r.label}</b><span class="cval">{r.value}</span></div>
                <p class="muted small">{[r.band, r.note].filter(Boolean).join(' · ')}</p>
              </div>
            </li>
          {/each}
        </ul>
      </Card>
    {/if}

    {#if d.weeks.length}
      <Card title={t('Kilometry po týdnech')}>
        <TrendChart label={t('Kilometry po týdnech před závodem {nazev}', { nazev: d.race.name })} kind="bar" points={d.weeks.map(([x, y]) => ({ x, y }))} xfmt={dm} fmt={(v) => num(v)} />
      </Card>
    {/if}
  {/if}
{/if}

<style>
  .hero {
    display: grid;
    grid-template-columns: 1fr 1fr;
    align-items: start;
    gap: var(--gap);
    margin-bottom: var(--gap);
  }
  /* na mobilu hlavní číslo přes celou šířku, ostatní po dvou */
  .hero > :global(:first-child) {
    grid-column: 1 / -1;
  }
  @media (min-width: 720px) {
    .hero {
      grid-template-columns: repeat(auto-fit, minmax(150px, 1fr));
    }
    .hero > :global(:first-child) {
      grid-column: auto;
    }
  }
  .verdict {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--sp-3);
  }
  .verdict p,
  .adjust {
    margin: 0;
  }
  .adjust {
    margin-top: var(--sp-3);
    font-weight: var(--fw-bold);
  }
  :global(.card) + :global(.card) {
    margin-top: var(--gap);
  }
  .preds,
  .checks {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    gap: var(--sp-4);
  }
  .ptop {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    gap: var(--sp-2);
  }
  .ptime b {
    font-size: var(--fs-lg);
  }
  .track {
    position: relative;
    height: 14px;
    margin: var(--sp-2) 0;
    border-radius: 7px;
    background: var(--surface-3);
  }
  .track span {
    position: absolute;
    top: 50%;
    transform: translate(-50%, -50%);
  }
  .dot,
  .lg.dot {
    width: 12px;
    height: 12px;
    border-radius: 50%;
    background: var(--c-pace);
    box-shadow: 0 0 0 2px var(--surface);
  }
  .goal,
  .lg.goal {
    width: 2px;
    height: 20px;
    background: var(--text);
  }
  .result,
  .lg.result {
    width: 10px;
    height: 10px;
    transform: translate(-50%, -50%) rotate(45deg) !important;
    background: var(--accent);
  }
  .legend {
    display: flex;
    flex-wrap: wrap;
    gap: var(--sp-4);
    margin: var(--sp-4) 0 0;
  }
  .legend span {
    display: inline-flex;
    align-items: center;
    gap: var(--sp-2);
  }
  .lg {
    display: inline-block;
    position: static;
  }
  .lg.result {
    transform: rotate(45deg) !important;
  }
  .small {
    font-size: var(--fs-sm);
    margin: 0;
  }
  .grid2 {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: var(--gap);
  }
  .splitbar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--sp-3);
    margin: var(--sp-4) 0 var(--sp-3);
  }
  .splits {
    width: 100%;
    max-width: 420px;
  }
  .num {
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  .checks li {
    display: flex;
    gap: var(--sp-3);
    align-items: flex-start;
  }
  .ic {
    flex: none;
    margin-top: 2px;
  }
  .ok .ic {
    color: var(--ok);
  }
  .warn .ic {
    color: var(--warn);
  }
  .bad .ic {
    color: var(--bad);
  }
  .ctext {
    flex: 1;
    min-width: 0;
  }
  .crow {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    gap: var(--sp-2);
  }
  .cval {
    font-variant-numeric: tabular-nums;
    font-weight: var(--fw-bold);
  }
  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip: rect(0 0 0 0);
  }
</style>
