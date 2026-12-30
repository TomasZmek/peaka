<script lang="ts">
  import { locale, t } from '../lib/i18n.svelte';
  import { post, del } from '../lib/api';
  import type { CalPlan, EasyPace, PlanMoved } from '../lib/types';
  import { duration, paceSec } from '../lib/format';

  // `plan` = úprava existující položky, jinak nová na den `date`
  let {
    open = $bindable(false),
    plan = null,
    date = '',
    statuses,
    easy = null,
    onsaved,
    onmoved,
  }: {
    open?: boolean;
    plan?: CalPlan | null;
    date?: string;
    statuses: [string, string][];
    easy?: EasyPace | null;
    onsaved: () => void;
    /** Přesun na jiný den (#251): rodič ukáže potvrzení se Zpět. */
    onmoved?: (p: CalPlan, r: PlanMoved) => void;
  } = $props();

  let dlg: HTMLDialogElement;
  let f = $state({ date: '', text: '', status: 'planned', rpe: '', feeling: '' });
  let error = $state('');
  let busy = $state(false);
  let moveTo = $state('');

  $effect(() => {
    if (!dlg) return;
    if (open && !dlg.open) {
      f = {
        date: date,
        text: plan?.text ?? '',
        status: plan?.status ?? 'planned',
        rpe: plan?.rpe != null ? String(plan.rpe) : '',
        feeling: plan?.feeling ?? '',
      };
      error = '';
      moveTo = '';
      dlg.showModal();
    } else if (!open && dlg.open) dlg.close();
  });

  const editable = $derived(!plan || plan.manual);
  // přesunout jde jakýkoli trénink kromě hotového, na jakýkoli den (#251, #288)
  const movable = $derived(!!plan && plan.state !== 'done' && plan.status !== 'done');
  const ps = $derived(plan?.workout?.push ?? null);
  const fmtDay = (d: string) => new Date(d + 'T12:00:00').toLocaleDateString(locale(), { weekday: 'short', day: 'numeric', month: 'numeric' });
  const fmtAt = (s: string | null) => (s ? new Date(s).toLocaleString(locale(), { day: 'numeric', month: 'numeric', hour: '2-digit', minute: '2-digit' }) : '');
  // kroky tréninku: odsazené řádky patří pod opakování nad nimi
  const steps = $derived.by(() => {
    const out: { line: string; sub: string[] }[] = [];
    for (const l of plan?.workout?.lines ?? []) {
      if (l.startsWith('  ') && out.length) out[out.length - 1].sub.push(l.trim());
      else out.push({ line: l, sub: [] });
    }
    return out;
  });

  async function save(e: SubmitEvent) {
    e.preventDefault();
    busy = true;
    error = '';
    try {
      const body: Record<string, string> = { status: f.status, rpe: f.rpe, feeling: f.feeling };
      if (editable) Object.assign(body, { date: f.date, text: f.text });
      // změna dne u ručního tréninku jde přes přesun: hlídá minulost a hned posílá do hodinek
      if (plan && editable && movable && f.date !== date) await post('/api/v1/plan/' + encodeURIComponent(plan.id) + '/presun', { date: f.date });
      if (plan) await post('/api/v1/plan/' + encodeURIComponent(plan.id), body);
      else await post('/api/v1/plan', body);
      open = false;
      onsaved();
    } catch (err) {
      error = (err as Error).message;
    } finally {
      busy = false;
    }
  }

  async function move() {
    if (!plan || !moveTo) return;
    busy = true;
    error = '';
    try {
      const r = await post<PlanMoved>('/api/v1/plan/' + encodeURIComponent(plan.id) + '/presun', { date: moveTo });
      open = false;
      onmoved?.(plan, r);
    } catch (err) {
      error = (err as Error).message;
    } finally {
      busy = false;
    }
  }

  async function remove() {
    if (!plan || !confirm(t('Smazat tuto položku plánu?'))) return;
    busy = true;
    try {
      await del('/api/v1/plan/' + encodeURIComponent(plan.id));
      open = false;
      onsaved();
    } catch (err) {
      error = (err as Error).message;
    } finally {
      busy = false;
    }
  }
</script>

<dialog bind:this={dlg} onclose={() => (open = false)} aria-labelledby="pd-title">
  <form onsubmit={save}>
    <h2 id="pd-title">{plan ? t('Trénink') : t('Nový trénink')}</h2>
    {#if editable}
      <label>{t('Den')}<input type="date" bind:value={f.date} required /></label>
      <label>{t('Trénink')}<textarea rows="3" bind:value={f.text} required placeholder={t('např. 10 km klus, 6×400 m')}></textarea></label>
    {:else}
      <p class="text">{plan?.text}</p>
      <p class="muted small">{t('Položka je z importu plánu, text se mění v tabulce trenéra.')}</p>
      {#if plan?.moved_from}<p class="muted small">{t('Přesunuto z {den}; když trenér trénink v tabulce změní, platí tabulka.', { den: fmtDay(plan.moved_from) })}</p>{/if}
      {#if movable}
        <div class="move">
          <label>{t('Přesunout na')}<input type="date" bind:value={moveTo} /></label>
          <button type="button" class="btn" onclick={move} disabled={busy || !moveTo || moveTo === date}>{t('Přesunout')}</button>
        </div>
      {/if}
    {/if}
    {#if plan?.workout}
      <section class="wo" aria-label={t('Trénink do hodinek')}>
        {#if plan.workout.status === 'ok'}
          <h3>
            {plan.workout.name}{#if plan.workout.km}<span class="muted">&nbsp;· {t('cca {km} km', { km: plan.workout.km.toLocaleString(locale()) })}</span>{/if}{#if plan.workout.min}<span class="muted">&nbsp;· {t('cca {cas}', { cas: duration(plan.workout.min * 60) })}</span>{/if}
          </h3>
          {#if easy}<p class="muted small">{t('Odhad s volným tempem {tempo}/km ({zdroj}).', { tempo: paceSec(easy.sec_per_km), zdroj: easy.source })}</p>{/if}
          {#if ps}
            <p class={['push', ps.state]}>
              {#if ps.state === 'sent'}✓ {t('V hodinkách (odesláno {kdy})', { kdy: fmtAt(ps.at) })}
              {:else if ps.state === 'failed'}⚠ {t('Odeslání se nepovedlo: {duvod}', { duvod: ps.note })}
              {:else if ps.state === 'queued'}{t('Trénink se přesunul, odesílá se do hodinek…')}
              {:else}{t('Do hodinek zatím neposláno ({duvod})', { duvod: ps.note })}{/if}
            </p>
          {/if}
          <ol>
            {#each steps as s, i (i)}
              <li>
                {s.line}
                {#if s.sub.length}<ul>{#each s.sub as x, j (j)}<li>{x}</li>{/each}</ul>{/if}
              </li>
            {/each}
          </ol>
        {:else}
          <p class="warn">⚠ {t('Ke kontrole: {duvod}', { duvod: plan.workout.reason })}</p>
          <p class="small muted">{t('Peaka tenhle zápis nepřevede na kroky, do hodinek ho nepošle.')}</p>
        {/if}
      </section>
    {/if}
    <div class="row">
      <label>{t('Stav')}
        <select bind:value={f.status}>
          {#each statuses as [k, l] (k)}<option value={k}>{l}</option>{/each}
        </select>
      </label>
      <label>{t('RPE (1–10)')}<input type="number" min="1" max="10" step="1" bind:value={f.rpe} inputmode="numeric" /></label>
    </div>
    <label>{t('Pocity')}<textarea rows="2" bind:value={f.feeling} placeholder={t('jak se běželo')}></textarea></label>
    {#if plan?.activity}
      <p class="small muted">{plan.auto ? t('Aktivita spárovaná automaticky podle dne a typu.') : t('Aktivita propojená ručně.')}</p>
    {/if}
    {#if error}<p class="err" role="alert">{error}</p>{/if}
    <div class="actions">
      {#if plan?.manual}<button type="button" class="btn btn-danger" onclick={remove} disabled={busy}>{t('Smazat')}</button>{/if}
      <span class="sp"></span>
      <button type="button" class="btn" onclick={() => (open = false)}>{t('Zrušit')}</button>
      <button class="btn btn-primary" disabled={busy}>{t('Uložit')}</button>
    </div>
  </form>
</dialog>

<style>
  dialog {
    border: 1px solid var(--line);
    border-radius: var(--radius);
    background: var(--surface);
    color: var(--text);
    padding: 24px;
    width: min(480px, calc(100vw - 32px));
    box-shadow: 0 20px 50px rgb(0 0 0 / 0.25);
  }
  dialog::backdrop {
    background: rgb(15 23 42 / 0.45);
  }
  /* na telefonu spodní list na dosah palce (#256) */
  @media (max-width: 860px) {
    dialog[open] {
      margin: auto 0 0;
      width: 100%;
      max-width: 100%;
      max-height: 90vh;
      border-radius: var(--r-xl) var(--r-xl) 0 0;
      border-bottom: 0;
      padding-bottom: calc(24px + env(safe-area-inset-bottom, 0px));
    }
  }
  h2 {
    margin: 0 0 16px;
    font-size: var(--fs-lg);
  }
  form {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  label {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: var(--fs-sm);
    color: var(--text-2);
    flex: 1;
  }
  input,
  select,
  textarea {
    font: inherit;
    font-size: var(--fs-base);
    padding: 8px 10px;
    border: 1px solid var(--line);
    border-radius: var(--radius-sm);
    background: var(--surface);
    color: var(--text);
  }
  textarea {
    resize: vertical;
  }
  .row,
  .move {
    display: flex;
    gap: 12px;
  }
  .move {
    align-items: flex-end;
  }
  .wo {
    border: 1px solid var(--line);
    border-radius: var(--radius-sm);
    padding: 8px 12px;
    font-size: var(--fs-sm);
  }
  .wo h3 {
    margin: 0 0 4px;
    font-size: var(--fs-md);
  }
  .wo ol {
    margin: 0;
    padding-left: 20px;
  }
  .wo ul {
    margin: 0;
    padding-left: 18px;
    list-style: circle;
  }
  .push {
    margin: 0 0 4px;
    color: var(--text-2);
  }
  .push.sent {
    color: var(--ok);
  }
  .push.failed {
    color: var(--warn);
  }
  .wo .warn {
    margin: 0;
    color: var(--warn);
  }
  .text {
    margin: 0;
    font-weight: var(--fw-semibold);
  }
  .small {
    font-size: var(--fs-sm);
    margin: 0;
  }
  .err {
    color: var(--bad);
    margin: 0;
  }
  .actions {
    display: flex;
    gap: 8px;
    margin-top: 4px;
  }
  .sp {
    flex: 1;
  }
</style>
