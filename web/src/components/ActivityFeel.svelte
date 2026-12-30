<script lang="ts">
  // RPE a pocit z aktivity (#248): stupnice Borg CR-10 jedním klepnutím a volný text. Bez zápisu u aktivity
  // se ukáže RPE z položky plánu, ke které aktivita patří.
  import { Button, Card } from '../lib/ui';
  import { put } from '../lib/api';
  import { t } from '../lib/i18n.svelte';

  type Feel = { rpe: number | null; feeling: string; source: 'activity' | 'plan' };
  let { id, feel = $bindable(), canEdit = true }: { id: string; feel: Feel | null; canEdit?: boolean } = $props();

  const LABELS: Record<number, string> = {
    1: t('velmi lehké'),
    3: t('lehké'),
    5: t('středně těžké'),
    7: t('těžké'),
    9: t('velmi těžké'),
    10: t('maximum'),
  };
  const word = (n: number) => LABELS[n] ?? LABELS[n - 1] ?? '';

  let editing = $state(false);
  let rpe = $state<number | null>(null);
  let text = $state('');
  let busy = $state(false);
  let error = $state('');

  function start() {
    rpe = feel?.rpe ?? null;
    text = feel?.feeling ?? '';
    error = '';
    editing = true;
  }
  async function save(e: SubmitEvent) {
    e.preventDefault();
    busy = true;
    error = '';
    try {
      await put(`/api/v1/aktivity/${encodeURIComponent(id)}/pocit`, { rpe, feeling: text });
      feel = rpe == null && !text.trim() ? null : { rpe, feeling: text.trim(), source: 'activity' };
      editing = false;
    } catch (err) {
      error = (err as Error).message;
    } finally {
      busy = false;
    }
  }
</script>

<Card title={t('Jak to šlo')}>
  {#snippet actions()}
    {#if canEdit && !editing}<Button size="sm" variant="ghost" icon={feel ? 'pencil' : 'plus'} onclick={start}>{feel ? t('Upravit') : t('Zapsat RPE')}</Button>{/if}
  {/snippet}
  {#if editing}
    <form onsubmit={save}>
      <fieldset>
        <legend>{t('Námaha (RPE 1–10)')}</legend>
        <div class="opts" role="radiogroup" aria-label={t('Námaha (RPE 1–10)')}>
          {#each [1, 2, 3, 4, 5, 6, 7, 8, 9, 10] as n (n)}
            <button type="button" role="radio" aria-checked={rpe === n} aria-label={`${n} ${word(n)}`} class={{ on: rpe === n }} onclick={() => (rpe = rpe === n ? null : n)}>{n}</button>
          {/each}
        </div>
        <p class="muted small">{rpe ? `${rpe}: ${word(rpe)}` : t('1 = velmi lehké, 10 = maximum')}</p>
      </fieldset>
      <textarea class="input" rows="2" maxlength="2000" bind:value={text} placeholder={t('Pocit (nepovinné): nohy, dech, co šlo dobře…')} aria-label={t('Pocit')}></textarea>
      <div class="acts">
        <Button variant="primary" type="submit" {busy}>{t('Uložit')}</Button>
        <Button variant="ghost" type="button" onclick={() => (editing = false)}>{t('Zrušit')}</Button>
      </div>
      {#if error}<p class="msg-err" role="alert">{error}</p>{/if}
    </form>
  {:else if feel}
    <p class="sum">
      {#if feel.rpe != null}<b class="num big">{feel.rpe}</b><span class="muted">/10 · {word(Math.round(feel.rpe))}</span>{/if}
      {#if feel.source === 'plan'}<small class="muted"> · {t('z plánu')}</small>{/if}
    </p>
    {#if feel.feeling}<p class="note">{feel.feeling}</p>{/if}
  {:else}
    <p class="muted">{t('Zatím bez hodnocení. RPE × délka dává zátěž podle pocitu.')}</p>
  {/if}
</Card>

<style>
  form {
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
  }
  fieldset {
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
    grid-template-columns: repeat(10, minmax(0, 1fr));
    gap: 4px;
    max-width: 520px;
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
    padding: 0;
  }
  .opts button:hover {
    border-color: var(--accent);
  }
  .opts button.on {
    background: var(--accent);
    border-color: var(--accent);
    color: var(--on-accent, #fff);
  }
  @media (max-width: 480px) {
    .opts {
      grid-template-columns: repeat(5, minmax(0, 1fr));
    }
  }
  textarea {
    max-width: 520px;
  }
  .acts {
    display: flex;
    gap: var(--sp-2);
  }
  .small {
    font-size: var(--fs-sm);
    margin: var(--sp-1) 0 0;
  }
  .sum {
    margin: 0;
    display: flex;
    align-items: baseline;
    gap: var(--sp-1);
  }
  .big {
    font-size: var(--fs-xl, 1.6rem);
  }
  .note {
    margin: var(--sp-2) 0 0;
    white-space: pre-line;
  }
</style>
