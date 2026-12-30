<script lang="ts">
  // Ranní check-in (#248): pět stupnic 1–5 (5 = nejlepší), příznaky nemoci a poznámka. Na mobilu jedním palcem:
  // každá stupnice je řada pěti velkých tlačítek s popisem obou konců (vzor: Daylio, wellness dotazníky ve sportu).
  // Na Přehledu se po vyplnění sbalí na řádek se skóre (`compact`).
  import { Button, Card, Notice } from '../lib/ui';
  import { del, get, put } from '../lib/api';
  import { t } from '../lib/i18n.svelte';

  type Item = { date: string; scales: Record<string, number>; sick: boolean; note: string; score: number | null };
  type Overview = { items: Item[]; today: Item | null; week: number | null; base: number | null };

  let { compact = false, canEdit = true, onsaved }: { compact?: boolean; canEdit?: boolean; onsaved?: () => void } = $props();

  const SCALES = [
    { key: 'energy', label: t('Energie'), low: t('vyčerpaný'), high: t('plný energie') },
    { key: 'muscles', label: t('Svaly'), low: t('silná bolest'), high: t('svěží') },
    { key: 'mood', label: t('Nálada'), low: t('špatná'), high: t('skvělá') },
    { key: 'sleep', label: t('Spánek'), low: t('nevyspalý'), high: t('výborně') },
    { key: 'stress', label: t('Psychická pohoda'), low: t('velký stres'), high: t('klid') },
  ];

  const today = new Date().toLocaleDateString('sv-SE');
  let data = $state<Overview | null>(null);
  let error = $state('');
  let editing = $state(false);
  let form = $state<{ scales: Record<string, number | null>; sick: boolean; note: string }>({ scales: {}, sick: false, note: '' });
  let showNote = $state(false);
  let busy = $state(false);
  let formError = $state('');

  async function load() {
    try {
      data = await get<Overview>('/api/v1/stav?days=14');
      error = '';
      if (!data.today && canEdit) start();
    } catch (e) {
      error = (e as Error).message;
    }
  }
  load();

  function start() {
    const c = data?.today;
    form = { scales: Object.fromEntries(SCALES.map((s) => [s.key, c?.scales[s.key] ?? null])), sick: c?.sick ?? false, note: c?.note ?? '' };
    showNote = !!c?.note;
    formError = '';
    editing = true;
  }
  const filled = $derived(SCALES.filter((s) => form.scales[s.key] != null).length);

  async function save(e: SubmitEvent) {
    e.preventDefault();
    busy = true;
    formError = '';
    try {
      await put(`/api/v1/stav/${today}`, { ...form.scales, sick: form.sick, note: form.note });
      editing = false;
      await load();
      onsaved?.();
    } catch (err) {
      formError = (err as Error).message;
    } finally {
      busy = false;
    }
  }
  async function remove() {
    busy = true;
    try {
      await del(`/api/v1/stav/${today}`);
      await load();
    } finally {
      busy = false;
    }
  }
  const tone = (s: number | null | undefined) => (s == null ? '' : s >= 70 ? 'good' : s >= 45 ? 'mid' : 'low');
</script>

{#if error}
  <Notice tone="bad">{t('Check-in nejde načíst: {chyba}', { chyba: error })}</Notice>
{:else if data && (editing || !compact || data.today)}
  <Card title={t('Jak se dnes cítíš?')} sub={editing ? t('Ranní check-in, zabere pár vteřin. 5 = nejlepší.') : ''}>
    {#snippet actions()}
      {#if !editing && data?.today && canEdit}<Button size="sm" variant="ghost" icon="pencil" onclick={start}>{t('Upravit')}</Button>{/if}
    {/snippet}
    {#if editing}
      <form onsubmit={save}>
        {#each SCALES as s (s.key)}
          <fieldset class="scale">
            <legend>{s.label}</legend>
            <div class="opts" role="radiogroup" aria-label={s.label}>
              {#each [1, 2, 3, 4, 5] as n (n)}
                <button
                  type="button"
                  role="radio"
                  aria-checked={form.scales[s.key] === n}
                  aria-label={`${s.label}: ${n}${n === 1 ? ` (${s.low})` : n === 5 ? ` (${s.high})` : ''}`}
                  class={{ on: form.scales[s.key] === n }}
                  onclick={() => (form.scales[s.key] = form.scales[s.key] === n ? null : n)}>{n}</button
                >
              {/each}
            </div>
            <div class="ends" aria-hidden="true"><span>{s.low}</span><span>{s.high}</span></div>
          </fieldset>
        {/each}
        <label class="sick"><input type="checkbox" bind:checked={form.sick} /> {t('Příznaky nemoci (rýma, teplota, bolest v krku)')}</label>
        {#if showNote}
          <textarea class="input" rows="2" maxlength="1000" bind:value={form.note} placeholder={t('Poznámka (nepovinné)')} aria-label={t('Poznámka')}></textarea>
        {:else}
          <button type="button" class="link" onclick={() => (showNote = true)}>{t('+ poznámka')}</button>
        {/if}
        <div class="acts">
          <Button variant="primary" type="submit" {busy} disabled={!filled && !form.sick && !form.note.trim()}>{t('Uložit')}</Button>
          {#if data.today}<Button variant="ghost" type="button" onclick={() => (editing = false)}>{t('Zrušit')}</Button>{/if}
        </div>
        {#if formError}<p class="msg-err" role="alert">{formError}</p>{/if}
      </form>
    {:else if data.today}
      {@render summary(data.today)}
    {:else}
      <p class="muted">{t('Dnes zatím bez check-inu.')}</p>
    {/if}
    {#if !compact && !editing && data.items.length}
      <ul class="hist" aria-label={t('Posledních 14 dní')}>
        {#each [...data.items].reverse() as c (c.date)}
          <li class={tone(c.score)} title={`${new Date(c.date).toLocaleDateString()}: ${c.score ?? '–'}/100${c.sick ? ` · ${t('nemoc')}` : ''}`}>
            <span class="bar" style:height={`${Math.max(8, c.score ?? 0)}%`}></span>
            <small>{new Date(c.date).getDate()}.</small>
          </li>
        {/each}
      </ul>
    {/if}
  </Card>
{/if}

{#snippet summary(c: Item)}
  <div class="sum">
    <b class={['num', 'score', tone(c.score)]}>{c.score ?? '–'}<small>/100</small></b>
    <span class="chips">
      {#each SCALES.filter((s) => c.scales[s.key] != null) as s (s.key)}<span class="chip">{s.label} <b class="num">{c.scales[s.key]}</b></span>{/each}
      {#if c.sick}<span class="chip warn">{t('nemoc')}</span>{/if}
    </span>
    {#if data?.week != null && data.base != null && !compact}
      <small class="muted">{t('Průměr 7 dní {a}, 28 dní {b}', { a: data.week, b: data.base })}</small>
    {/if}
    {#if !compact && canEdit}<button class="link" type="button" onclick={remove} disabled={busy}>{t('Smazat dnešní')}</button>{/if}
  </div>
  {#if c.note}<p class="note">{c.note}</p>{/if}
{/snippet}

<style>
  form {
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
  }
  .scale {
    border: 0;
    margin: 0;
    padding: 0;
  }
  legend {
    font-size: var(--fs-sm);
    font-weight: var(--fw-semibold);
    margin-bottom: var(--sp-1);
  }
  .opts {
    display: grid;
    grid-template-columns: repeat(5, 1fr);
    gap: var(--sp-1);
    max-width: 420px;
  }
  .opts button {
    min-height: 44px;
    border: 1px solid var(--line);
    border-radius: var(--r-sm);
    background: var(--surface);
    color: var(--text);
    font: inherit;
    font-weight: var(--fw-semibold);
    cursor: pointer;
  }
  .opts button:hover {
    border-color: var(--accent);
  }
  .opts button.on {
    background: var(--accent);
    border-color: var(--accent);
    color: var(--on-accent, #fff);
  }
  .ends {
    display: flex;
    justify-content: space-between;
    max-width: 420px;
    font-size: var(--fs-xs, 12px);
    color: var(--text-3, var(--text-2));
    margin-top: 2px;
  }
  .sick {
    display: flex;
    gap: var(--sp-2);
    align-items: center;
    font-size: var(--fs-sm);
    min-height: 44px;
  }
  .sick input {
    width: 20px;
    height: 20px;
  }
  textarea {
    max-width: 420px;
  }
  .link {
    align-self: flex-start;
    border: 0;
    background: none;
    padding: var(--sp-1) 0;
    color: var(--accent-text, var(--accent));
    font: inherit;
    font-size: var(--fs-sm);
    cursor: pointer;
  }
  .acts {
    display: flex;
    gap: var(--sp-2);
  }
  .sum {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--sp-2) var(--sp-3);
  }
  .score {
    font-size: var(--fs-xl, 1.6rem);
  }
  .score small {
    font-size: var(--fs-sm);
    color: var(--text-2);
  }
  .good {
    color: var(--good);
  }
  .mid {
    color: var(--warn);
  }
  .low {
    color: var(--bad);
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: var(--sp-1);
  }
  .chip {
    font-size: var(--fs-sm);
    padding: 2px var(--sp-2);
    border-radius: 999px;
    background: var(--surface-3);
    color: var(--text-2);
  }
  .chip.warn {
    color: var(--warn);
  }
  .note {
    margin: var(--sp-2) 0 0;
    font-size: var(--fs-sm);
    color: var(--text-2);
    white-space: pre-line;
  }
  .hist {
    list-style: none;
    display: flex;
    align-items: flex-end;
    gap: 4px;
    height: 72px;
    margin: var(--sp-3) 0 0;
    padding: 0;
  }
  .hist li {
    flex: 1;
    max-width: 28px;
    height: 100%;
    display: flex;
    flex-direction: column;
    justify-content: flex-end;
    align-items: center;
    gap: 2px;
  }
  .hist .bar {
    width: 100%;
    border-radius: 4px 4px 0 0;
    background: currentColor;
  }
  .hist small {
    font-size: 10px;
    color: var(--text-2);
  }
</style>
