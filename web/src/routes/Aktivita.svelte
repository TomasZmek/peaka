<script lang="ts">
  import { PageHeader, Button, Notice, Empty } from '../lib/ui';
  import { locale, t } from '../lib/i18n.svelte';
  import { get, del, ApiError } from '../lib/api';
  import { link, navigate } from '../lib/router.svelte';
  import { km, pace, duration, num, clock } from '../lib/format';
  import { icons, label } from '../lib/activity';
  import type { ActivityDetail } from '../lib/types';
  import { findIntervals, sheetText, runSheet } from '../lib/intervals';
  import { feelSheet } from '../lib/feel';
  import RouteMap from '../components/RouteMap.svelte';
  import StreamCharts from '../components/StreamCharts.svelte';
  import ActivityFeel from '../components/ActivityFeel.svelte';
  import ActivityAi, { type ActView } from '../components/ActivityAi.svelte';
  import type { Me } from '../lib/api';

  let { params, me }: { params: { id: string }; me: Me } = $props();

  let d = $state<ActivityDetail | null>(null);
  let error = $state('');
  let missing = $state(false);
  let hover = $state<number | null>(null);

  $effect(() => {
    const id = params.id;
    get<ActivityDetail>('/api/v1/aktivity/' + encodeURIComponent(id))
      .then((r) => {
        d = r;
        document.title = `${r.activity.name || label(r.activity.type)} · Peaka`;
      })
      .catch((e) => (e instanceof ApiError && e.status === 404 ? (missing = true) : (error = String(e.message ?? e))));
    return () => (document.title = 'Peaka');
  });

  const a = $derived(d?.activity);
  let delError = $state('');
  async function remove() {
    if (!a || !confirm(t('Smazat tuto ručně zapsanou aktivitu?'))) return;
    try {
      await del('/api/v1/aktivity/' + encodeURIComponent(String(a.id)));
      navigate('/aktivity');
    } catch (e) {
      delError = (e as Error).message;
    }
  }
  const n = (k: string) => (a && typeof a[k] === 'number' ? (a[k] as number) : null);
  const run = $derived(a?.group === 'beh' || a?.group === 'chuze');
  const speed = (v: number | null) => (v == null ? '–' : run ? pace(v) : num(v * 3.6, 1));
  const speedUnit = $derived(run ? '/km' : 'km/h');

  const stats = $derived(
    a
      ? [
          { l: t('Vzdálenost'), v: km(n('distance_m'), 2), u: 'km', show: n('distance_m') != null },
          { l: t('Čas'), v: duration(n('duration_s')), u: '', show: true },
          { l: run ? t('Tempo') : t('Rychlost'), v: speed(n('avg_speed')), u: speedUnit, show: n('avg_speed') != null },
          { l: t('Tep'), v: num(n('avg_hr')), u: n('max_hr') ? t('max {tep}', { tep: num(n('max_hr')) }) : '', show: n('avg_hr') != null },
          { l: t('Převýšení'), v: num(n('elevation_m')), u: 'm', show: n('elevation_m') != null },
          { l: t('Energie'), v: num(n('kcal')), u: 'kcal', show: n('kcal') != null },
          { l: t('Aerobní efekt'), v: num(n('aerobic_te'), 1), u: '', show: n('aerobic_te') != null },
        ].filter((s) => s.show)
      : [],
  );

  const map = $derived(d?.modules['activity-map']);
  // AI rozbor tréninku (#316); bez zapnutého modulu chybí
  const ai = $derived(d?.modules['ai-analysis'] as ActView | undefined);
  const hasRoute = $derived(!!(map && d?.streams && d.streams.lat.some((v) => v != null)));
  const hasStreams = $derived(!!d?.streams && d.streams.t.length > 1);

  const zoneTotal = $derived(d?.zones ? Math.max(1, d.zones.seconds.reduce((x, y) => x + y, 0)) : 1);
  const zoneColors = ['var(--z1)', 'var(--z2)', 'var(--z3)', 'var(--z4)', 'var(--z5)'];

  // kola: tempo jako pruh (rychlejší = delší) vůči nejpomalejšímu kolu
  const lapSpeeds = $derived((d?.laps ?? []).map((l) => l.avg_speed ?? 0));
  const lapMax = $derived(Math.max(0.1, ...lapSpeeds));
  const lapMin = $derived(Math.min(...lapSpeeds.filter((v) => v > 0), lapMax));
  const lapW = (v: number | null) => (v ? 30 + ((v - lapMin) / Math.max(0.01, lapMax - lapMin)) * 70 : 0);

  // intervaly (#158): úseky s tempem a tepem a zápis do tabulky
  const iv = $derived(run && d ? findIntervals(d.laps) : null);
  const ivText = $derived(iv ? sheetText(iv) : '');
  const ivHasCadence = $derived(!!iv?.groups.some((g) => g.laps.some((l) => l.cadence != null)));
  // ostatní běhy (#180): souhrn, u strukturovaného běhu i části podle hodinek
  const runText = $derived(
    a?.group === 'beh' && d && !iv ? runSheet(d.laps, { distance_m: n('distance_m'), duration_s: n('duration_s'), avg_hr: n('avg_hr') }) : '',
  );
  // pocit pro tabulku trenéra (#325): RPE, potíže, důvod úpravy a poznámka
  const feelText = $derived(d ? feelSheet(d.feel) : '');
  let copied = $state('');
  let ivArea = $state<HTMLTextAreaElement | null>(null);
  let feelArea = $state<HTMLTextAreaElement | null>(null);
  async function copySheet(text: string, area: HTMLTextAreaElement | null = ivArea, which = 'run') {
    try {
      // schránka jde jen přes https nebo localhost; na NASu po http zbývá označit text a execCommand
      if (navigator.clipboard && window.isSecureContext) await navigator.clipboard.writeText(text);
      else {
        area?.select();
        if (!document.execCommand('copy')) throw new Error(t('kopírování nejde'));
      }
      copied = which;
      setTimeout(() => (copied = ''), 2000);
    } catch {
      area?.select();
    }
  }

  function dateLong(start: string) {
    const dt = new Date(start.replace(' ', 'T'));
    return dt.toLocaleDateString(locale(), { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric' }) + ' · ' + start.slice(11, 16);
  }
</script>

{#if missing}
  <PageHeader title={t('Aktivita neexistuje.')} back={{ href: '/app/aktivity', label: t('Aktivity') }} />
  <div class="card"><Empty icon="search" title={t('Aktivita neexistuje.')}>{t('Možná byla sloučena s jiným záznamem téže aktivity.')}</Empty></div>
{:else if error}
  <PageHeader title={t('Aktivity')} back={{ href: '/app/aktivity', label: t('Aktivity') }} />
  <Notice tone="bad">{t('Aktivitu se nepodařilo načíst: {chyba}', { chyba: error })}</Notice>
{:else if !d || !a}
  <div class="sk title"></div>
  <div class="sk block"></div>
{:else}
  <PageHeader title={a.name || label(a.type)} subtitle={`${dateLong(a.start)} · ${label(a.type)}${a.source ? ` · ${a.source}` : ''}`} back={{ href: '/app/aktivity', label: t('Aktivity') }}>
    {#snippet icon()}<span class={['ico', a.group]}><svg viewBox="0 0 24 24" aria-hidden="true"><path d={icons[a.group]} /></svg></span>{/snippet}
  </PageHeader>

  {#if d.plan}
    <div class="plan"><span class="label">{t('Podle plánu')}</span>{d.plan}</div>
  {/if}

  <section class="stats card">
    {#each stats as s (s.l)}
      <div class="stat">
        <span class="label">{s.l}</span>
        <span class="v">{s.v}<small>{s.u}</small></span>
      </div>
    {/each}
  </section>

  <div class="feel"><ActivityFeel id={a.id} bind:feel={d.feel} canEdit={me.can.activities} /></div>

  {#if ai}
    {#key a.id}<div class="ai"><ActivityAi id={String(a.id)} view={ai} /></div>{/key}
  {/if}

  {#if iv}
    <section class="card intervals">
      <div class="ivhead">
        <h2>{t('Intervaly')}</h2>
        <span class="muted small0">{iv.source === 'watch' ? t('úseky podle hodinek') : t('odhad podle tempa kol')}</span>
      </div>
      {#each iv.groups as g, gi (gi)}
        <table class="ivtable">
          <thead>
            <tr>
              <th>{iv.groups.length > 1 && g.label ? g.label : '#'}</th>
              <th class="num">{t('čas')}</th>
              <th class="num">{t('tempo')}</th>
              <th class="num">{t('tep')}</th>
              <th class="num">{t('max')}</th>
              {#if ivHasCadence}<th class="num">{t('kadence')}</th>{/if}
            </tr>
          </thead>
          <tbody>
            {#each g.laps as l, i (l.lap)}
              <tr>
                <td class="muted">{i + 1}.{#if iv.groups.length === 1 && g.label}<span class="dist"> {km(l.distance_m, 2)} km</span>{/if}</td>
                <td class="num">{clock(l.duration_s)}</td>
                <td class="num ivpace"><b>{speed(l.avg_speed)}</b></td>
                <td class="num"><b>{num(l.avg_hr)}</b></td>
                <td class="num muted">{num(l.max_hr)}</td>
                {#if ivHasCadence}<td class="num muted">{num(l.cadence)}</td>{/if}
              </tr>
            {/each}
          </tbody>
          {#if g.laps.length > 1}
            <tfoot>
              <tr>
                <td class="muted">{t('průměr')}</td>
                <td></td>
                <td class="num ivpace"><b>{speed(g.avgSpeed)}</b></td>
                <td class="num">{num(g.laps.reduce((s, l) => s + (l.avg_hr ?? 0), 0) / Math.max(1, g.laps.filter((l) => l.avg_hr != null).length))}</td>
                <td></td>
                {#if ivHasCadence}<td></td>{/if}
              </tr>
            </tfoot>
          {/if}
        </table>
      {/each}
      <div class="sheet">
        <span class="label">{t('Zápis do tabulky')}</span>
        <textarea bind:this={ivArea} readonly rows={ivText.split('\n').length} value={ivText} aria-label={t('Zápis intervalů do tabulky')}></textarea>
        <button class="btn btn-sm" onclick={() => copySheet(ivText)}>{copied === 'run' ? t('Zkopírováno') : t('Kopírovat')}</button>
      </div>
    </section>
  {/if}

  {#if runText}
    <section class="card intervals">
      <div class="sheet">
        <span class="label">{t('Zápis do tabulky')}</span>
        <textarea bind:this={ivArea} readonly rows={runText.split('\n').length} value={runText} aria-label={t('Zápis běhu do tabulky')}></textarea>
        <button class="btn btn-sm" onclick={() => copySheet(runText)}>{copied === 'run' ? t('Zkopírováno') : t('Kopírovat')}</button>
      </div>
    </section>
  {/if}

  {#if feelText}
    <section class="card intervals">
      <div class="sheet">
        <span class="label">{t('Pocit do tabulky')}</span>
        <textarea bind:this={feelArea} readonly rows={feelText.split('\n').length} value={feelText} aria-label={t('Zápis pocitu do tabulky')}></textarea>
        <button class="btn btn-sm" onclick={() => copySheet(feelText, feelArea, 'feel')}>{copied === 'feel' ? t('Zkopírováno') : t('Kopírovat')}</button>
      </div>
    </section>
  {/if}

  {#if hasRoute || hasStreams}
    <section class={['main', { solo: !hasRoute || !hasStreams }]}>
      {#if hasRoute && map && d.streams}
        <div class="card mapcard"><RouteMap lat={d.streams.lat} lon={d.streams.lon} info={map} {hover} /></div>
      {/if}
      {#if hasStreams && d.streams}
        <div class="card"><StreamCharts s={d.streams} bind:hover /></div>
      {/if}
    </section>
  {:else}
    <Notice tone="info">{d.streams ? t('Zdroj k této aktivitě časovou řadu nedodal.') : t('Mapa a grafy se ještě nestáhly, modul je doplňuje postupně.')}</Notice>
  {/if}

  <div class="cols">
    {#if d.zones}
      <section class="card">
        <div class="card-head"><h2>{t('Tepové zóny')}</h2></div>
        <div class="zbar" aria-hidden="true">
          {#each d.zones.seconds as sec, i (i)}
            {#if sec > 0}<span style:width="{(sec / zoneTotal) * 100}%" style:background={zoneColors[i]}></span>{/if}
          {/each}
        </div>
        <table class="zones">
          <tbody>
            {#each d.zones.seconds as sec, i (i)}
              <tr>
                <th><i style:background={zoneColors[i]}></i>Z{i + 1}</th>
                <td class="muted">{d.zones.bounds[i][0]}–{d.zones.bounds[i][1] ?? 'max'}</td>
                <td class="bar"><span style:width="{(sec / zoneTotal) * 100}%" style:background={zoneColors[i]}></span></td>
                <td class="num">{clock(sec)}</td>
                <td class="num muted">{num((sec / zoneTotal) * 100)} %</td>
              </tr>
            {/each}
          </tbody>
        </table>
        <p class="muted small">
          {t('Zóny: {zdroj}', { zdroj: d.zones.source })}{d.zones.lt1 ? ` · ${t('aerobní práh {tep}', { tep: d.zones.lt1 })}` : ''}{d.zones.lt2 ? ` · ${t('anaerobní práh {tep}', { tep: d.zones.lt2 })}` : ''}.
          <a href="/app/zony" onclick={link}>{d.zones.kind === 'test' ? t('Zóny') : t('Zadat zóny z laktátového testu')}</a>
        </p>
      </section>
    {/if}

    {#if d.laps.length}
      <section class="card laps">
        <div class="card-head"><h2>{t('Kola')}</h2></div>
        <table>
          <thead>
            <tr><th>#</th><th class="num">km</th><th class="num">{t('čas')}</th><th>{run ? t('tempo') : t('rychlost')}</th><th class="num">{t('tep')}</th><th class="num">↑ m</th></tr>
          </thead>
          <tbody>
            {#each d.laps as l (l.lap)}
              <tr class={{ work: iv?.work.has(l.lap) }}>
                <td class="muted">{l.lap}</td>
                <td class="num">{km(l.distance_m, 2)}</td>
                <td class="num">{clock(l.duration_s)}</td>
                <td class="pace"><span class="pbar" style:width="{lapW(l.avg_speed)}%"></span><b>{speed(l.avg_speed)}</b></td>
                <td class="num">{num(l.avg_hr)}</td>
                <td class="num">{num(l.elevation_m)}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      </section>
    {/if}
  </div>

  {#if a.source === 'manual'}
    <p class="legacy">
      {t('Ručně zapsaná aktivita.')}
      <Button size="sm" variant="danger" icon="trash-2" onclick={remove}>{t('Smazat')}</Button>
      {#if delError}<span class="msg-err">{delError}</span>{/if}
    </p>
  {/if}
{/if}

<style>
  .ico {
    width: 48px;
    height: 48px;
    flex: none;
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
    width: 24px;
    height: 24px;
    fill: none;
    stroke: currentColor;
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .feel,
  .ai {
    margin-bottom: var(--gap);
  }
  .plan {
    display: flex;
    gap: 10px;
    align-items: baseline;
    background: var(--accent-soft);
    border-radius: var(--radius-sm);
    padding: 10px 14px;
    margin-bottom: 16px;
  }
  .plan .label {
    color: var(--accent-strong);
  }
  .stats {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(130px, 1fr));
    gap: 16px;
    margin-bottom: var(--gap);
  }
  .stat {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .stat .v {
    font-family: var(--font-num);
    font-size: var(--fs-2xl);
    font-weight: var(--fw-semibold);
    font-variant-numeric: tabular-nums;
    letter-spacing: -0.01em;
  }
  .stat small {
    font-family: var(--font);
    font-size: var(--fs-sm);
    font-weight: 400;
    color: var(--muted);
    margin-left: 4px;
  }
  .main {
    display: grid;
    grid-template-columns: minmax(0, 5fr) minmax(0, 6fr);
    gap: var(--gap);
    margin-bottom: var(--gap);
  }
  .main.solo {
    grid-template-columns: minmax(0, 1fr);
  }
  .mapcard {
    padding: 8px;
    display: flex;
    min-height: 420px;
  }
  .mapcard :global(.map) {
    flex: 1;
  }
  .cols {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(340px, 100%), 1fr));
    gap: var(--gap);
    align-items: start;
  }
  .zbar {
    display: flex;
    height: 10px;
    border-radius: var(--r-full);
    overflow: hidden;
    margin-bottom: 14px;
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: var(--fs-md);
  }
  th,
  td {
    padding: 6px 8px;
    text-align: left;
  }
  thead th {
    font-weight: var(--fw-medium);
    color: var(--muted);
    font-size: var(--fs-xs);
    text-transform: uppercase;
    letter-spacing: 0.04em;
    border-bottom: 1px solid var(--line);
  }
  tbody tr + tr td,
  tbody tr + tr th {
    border-top: 1px solid var(--line-soft);
  }
  .num {
    text-align: right;
    font-family: var(--font-num);
    font-variant-numeric: tabular-nums;
  }
  .zones th,
  .zones td {
    white-space: nowrap;
  }
  .zones th {
    font-weight: var(--fw-semibold);
  }
  .zones th i {
    display: inline-block;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    margin-right: 6px;
  }
  .zones .bar {
    width: 40%;
    min-width: 24px;
  }
  .zones .bar span {
    display: block;
    height: 8px;
    border-radius: var(--r-xs);
    min-width: 2px;
  }
  .pace {
    position: relative;
    min-width: 110px;
  }
  .pbar {
    position: absolute;
    left: 8px;
    top: 7px;
    bottom: 7px;
    max-width: calc(100% - 16px);
    background: var(--accent-soft);
    border-radius: var(--r-xs);
  }
  .pace b {
    position: relative;
    font-family: var(--font-num);
    font-weight: var(--fw-semibold);
    padding-left: 6px;
  }
  .small {
    font-size: var(--fs-sm);
    margin: 12px 0 0;
  }
  .intervals {
    margin-bottom: var(--gap);
  }
  .ivhead {
    display: flex;
    gap: 10px;
    align-items: baseline;
    flex-wrap: wrap;
    margin-bottom: 6px;
  }
  .ivhead h2 {
    margin: 0;
  }
  .small0 {
    font-size: var(--fs-sm);
  }
  .ivtable {
    max-width: 560px;
    margin-bottom: 12px;
  }
  .ivtable b {
    font-family: var(--font-num);
    font-weight: var(--fw-semibold);
  }
  .ivpace b {
    color: var(--accent-strong);
  }
  .ivtable tfoot td {
    border-top: 1px solid var(--line);
  }
  .dist {
    font-size: var(--fs-xs);
  }
  .sheet {
    display: flex;
    gap: 10px;
    align-items: flex-start;
    flex-wrap: wrap;
  }
  .sheet .label {
    flex-basis: 100%;
    color: var(--muted);
    font-size: var(--fs-xs);
    text-transform: uppercase;
    letter-spacing: 0.04em;
  }
  .sheet textarea {
    flex: 1;
    min-width: 0;
    resize: vertical;
    font-family: var(--font-num);
    font-size: var(--fs-md);
    padding: 8px 10px;
    border: 1px solid var(--line);
    border-radius: var(--radius-sm);
    background: var(--surface-2);
    color: var(--text);
  }
  .laps tr.work td {
    background: var(--accent-soft);
  }
  .note,
  .legacy {
    margin-top: 24px;
    font-size: var(--fs-sm);
  }
  .legacy {
    display: flex;
    gap: 10px;
    align-items: center;
    color: var(--muted);
  }
  .sk {
    border-radius: var(--radius);
    background: linear-gradient(90deg, var(--line-soft), var(--surface-2), var(--line-soft));
    background-size: 200% 100%;
    animation: sk 1.2s infinite;
    margin-bottom: 16px;
  }
  .sk.title {
    height: 56px;
    width: 50%;
  }
  .sk.block {
    height: 420px;
  }
  @keyframes sk {
    to {
      background-position: -200% 0;
    }
  }
  @media (max-width: 1100px) {
    .main {
      grid-template-columns: minmax(0, 1fr);
    }
    .mapcard {
      min-height: 340px;
    }
  }
</style>
