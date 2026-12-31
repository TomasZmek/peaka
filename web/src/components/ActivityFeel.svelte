<script lang="ts">
  // RPE a pocit z aktivity (#248): stupnice Borg CR-10 jedním klepnutím a volný text. Bez zápisu u aktivity
  // se ukáže sebehodnocení z hodinek (#325), jinak RPE z položky plánu, ke které aktivita patří.
  // Zdravotní potíže a důvod úpravy tréninku (#325) jsou volby, ať je AI rozbor nemusí vyčíst z textu.
  import { Badge, Button, Card } from '../lib/ui';
  import { put } from '../lib/api';
  import { t } from '../lib/i18n.svelte';
  import { type Feel, type Health, type Changed, HEALTH, CHANGED, healthLabel, changedLabel, rpeWord as word, garminFeelLabel, healthText } from '../lib/feel';

  let { id, feel = $bindable(), canEdit = true }: { id: string; feel: Feel | null; canEdit?: boolean } = $props();

  let editing = $state(false);
  let rpe = $state<number | null>(null);
  let text = $state('');
  let health = $state<Health[]>([]);
  let painWhere = $state('');
  let changed = $state<Changed>('');
  let busy = $state(false);
  let error = $state('');

  // RPE z hodinek se jen nabídne: bez vlastní volby platí dál hodnota z hodinek
  const garminRpe = $derived(feel?.rpe_source === 'garmin' ? feel.rpe : null);

  function start() {
    rpe = feel?.rpe_source === 'activity' || feel?.source === 'plan' ? (feel?.rpe ?? null) : null;
    text = feel?.source === 'plan' ? '' : (feel?.feeling ?? '');
    health = [...(feel?.health ?? [])];
    painWhere = feel?.pain_where ?? '';
    changed = feel?.changed ?? '';
    error = '';
    editing = true;
  }
  function toggle(h: Health) {
    health = health.includes(h) ? health.filter((x) => x !== h) : [...health, h];
  }
  async function save(e: SubmitEvent) {
    e.preventDefault();
    busy = true;
    error = '';
    const body = { rpe, feeling: text.trim(), health, pain_where: health.includes('pain') ? painWhere.trim() : '', changed };
    try {
      await put(`/api/v1/aktivity/${encodeURIComponent(id)}/pocit`, body);
      const empty = rpe == null && !body.feeling && !health.length && !changed;
      const grpe = garminRpe;
      const gfeel = feel?.garmin_feel ?? null;
      feel =
        empty && grpe == null && gfeel == null
          ? null
          : {
              rpe: rpe ?? grpe,
              rpe_source: rpe != null ? 'activity' : grpe != null ? 'garmin' : '',
              feeling: body.feeling,
              source: empty ? 'garmin' : 'activity',
              garmin_feel: gfeel,
              health: body.health,
              pain_where: body.pain_where,
              changed,
            };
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
            <button type="button" role="radio" aria-checked={rpe === n} aria-label={`${n} ${word(n)}`} class={{ on: rpe === n, hint: rpe == null && garminRpe === n }} onclick={() => (rpe = rpe === n ? null : n)}>{n}</button>
          {/each}
        </div>
        <p class="muted small">
          {#if rpe}{rpe}: {word(rpe)}{:else if garminRpe != null}{t('Z hodinek {rpe}: {slovo}. Bez volby platí hodnota z hodinek.', { rpe: garminRpe, slovo: word(Math.round(garminRpe)) })}{:else}{t('1 = velmi lehké, 10 = maximum')}{/if}
        </p>
      </fieldset>
      <fieldset>
        <legend>{t('Zdraví')}</legend>
        <div class="tags" role="group" aria-label={t('Zdraví')}>
          {#each HEALTH as h (h)}
            <button type="button" aria-pressed={health.includes(h)} class={{ on: health.includes(h) }} onclick={() => toggle(h)}>{healthLabel(h)}</button>
          {/each}
        </div>
        {#if health.includes('pain')}
          <input class="input" maxlength="100" bind:value={painWhere} placeholder={t('Kde bolí (lýtko, koleno, achilovka…)')} aria-label={t('Kde bolí')} />
        {/if}
        {#if !health.length}<p class="muted small">{t('Bez volby = bez potíží.')}</p>{/if}
      </fieldset>
      <fieldset>
        <legend>{t('Trénink jsem zkrátil nebo upravil kvůli')}</legend>
        <div class="tags" role="radiogroup" aria-label={t('Trénink jsem zkrátil nebo upravil kvůli')}>
          {#each CHANGED as c (c)}
            <button type="button" role="radio" aria-checked={changed === c} class={{ on: changed === c }} onclick={() => (changed = changed === c ? '' : c)}>{changedLabel(c)}</button>
          {/each}
        </div>
      </fieldset>
      <textarea class="input" rows="3" maxlength="2000" bind:value={text} placeholder={t('Poznámka (nepovinné): jak se běželo, co se stalo, nohy, dech…')} aria-label={t('Pocit')}></textarea>
      <div class="acts">
        <Button variant="primary" type="submit" {busy}>{t('Uložit')}</Button>
        <Button variant="ghost" type="button" onclick={() => (editing = false)}>{t('Zrušit')}</Button>
      </div>
      {#if error}<p class="msg-err" role="alert">{error}</p>{/if}
    </form>
  {:else if feel}
    <p class="sum">
      {#if feel.rpe != null}<b class="num big">{feel.rpe}</b><span class="muted">/10 · {word(Math.round(feel.rpe))}</span>{/if}
      {#if feel.rpe_source === 'garmin'}<small class="muted"> · {t('z hodinek')}</small>{:else if feel.source === 'plan'}<small class="muted"> · {t('z plánu')}</small>{/if}
    </p>
    {#if feel.garmin_feel != null}<p class="muted small">{t('Pocit v hodinkách: {pocit}', { pocit: garminFeelLabel(feel.garmin_feel) })}</p>{/if}
    {#if feel.health?.length || feel.changed}
      <p class="badges">
        {#if feel.health?.length}<Badge tone="warn" icon="triangle-alert">{healthText(feel)}</Badge>{/if}
        {#if feel.changed}<Badge>{t('Upraveno kvůli: {duvod}', { duvod: changedLabel(feel.changed) })}</Badge>{/if}
      </p>
    {/if}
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
  .opts button.hint {
    border-color: var(--accent);
    border-style: dashed;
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
  textarea,
  input {
    max-width: 520px;
  }
  input {
    margin-top: var(--sp-2);
  }
  .tags {
    display: flex;
    flex-wrap: wrap;
    gap: var(--sp-1);
  }
  .tags button {
    min-height: 40px;
    padding: 0 var(--sp-3);
    border: 1px solid var(--line);
    border-radius: 999px;
    background: var(--surface);
    color: var(--text);
    font: inherit;
    font-size: var(--fs-sm);
    cursor: pointer;
  }
  .tags button:hover {
    border-color: var(--accent);
  }
  .tags button.on {
    background: var(--accent);
    border-color: var(--accent);
    color: var(--on-accent, #fff);
  }
  .badges {
    display: flex;
    flex-wrap: wrap;
    gap: var(--sp-1);
    margin: var(--sp-2) 0 0;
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
