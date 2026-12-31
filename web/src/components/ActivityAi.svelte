<script lang="ts" module>
  // AI rozbor jednoho tréninku (#316): trénink proti podobným z posledních 12 týdnů. Text je od modelu
  // (nedůvěryhodný), jen se vypíše.
  export type ActAnalysis = {
    status: 'good' | 'ok' | 'caution' | 'warning';
    headline: string;
    summary: string;
    positives: string[];
    concerns: string[];
    tips: string[];
  };
  export type ActInsight = { activity_id: string; created_at: string; model: string; analysis: ActAnalysis; input?: unknown };
  export type ActView = { configured: boolean; can_write: boolean; analysis: ActInsight | null };
</script>

<script lang="ts">
  import { Card, Badge, Button, Notice } from '../lib/ui';
  import { locale, t } from '../lib/i18n.svelte';
  import { get, post } from '../lib/api';
  import { link } from '../lib/router.svelte';
  import { untrack } from 'svelte';

  let { id, view }: { id: string; view: ActView } = $props();

  // výchozí stav z detailu aktivity; rodič komponentu při změně aktivity vytvoří znovu ({#key})
  let data = $state<ActView>(untrack(() => view));
  let busy = $state(false);
  let error = $state('');
  let sent = $state<string | null>(null);
  const url = $derived('/m/ai-analysis/aktivita/' + encodeURIComponent(id));

  const a = $derived(data.analysis?.analysis);
  const status = $derived(
    ({
      good: { tone: 'ok', icon: 'circle-check', label: t('Povedený') },
      ok: { tone: 'info', icon: 'circle-check', label: t('V pořádku') },
      caution: { tone: 'warn', icon: 'triangle-alert', label: t('Pozor') },
      warning: { tone: 'bad', icon: 'circle-x', label: t('Varování') },
    } as const)[a?.status ?? 'ok'] ?? { tone: 'info', icon: 'circle-check', label: t('V pořádku') },
  );
  const created = (s: string) => new Date(s).toLocaleString(locale(), { dateStyle: 'medium', timeStyle: 'short' });

  async function analyze() {
    busy = true;
    error = '';
    try {
      data = await post<ActView>(url);
      sent = null;
    } catch (e) {
      error = (e as Error).message;
    } finally {
      busy = false;
    }
  }

  async function toggleSent() {
    if (sent !== null) {
      sent = null;
      return;
    }
    try {
      const v = await get<ActView>(url);
      sent = JSON.stringify(v.analysis?.input ?? {}, null, 2);
    } catch (e) {
      error = (e as Error).message;
    }
  }
</script>

<Card title={t('AI rozbor tréninku')} sub={data.analysis ? t('{datum} · model {model}', { datum: created(data.analysis.created_at), model: data.analysis.model }) : ''}>
  {#snippet actions()}
    {#if data.configured && data.can_write}
      <Button size="sm" variant={a ? 'ghost' : 'primary'} icon="sparkles" {busy} onclick={analyze}>{a ? t('Znovu') : t('Rozebrat trénink')}</Button>
    {/if}
  {/snippet}

  {#if a}
    <div class="ins">
      <div class="head">
        <Badge tone={status.tone} icon={status.icon}>{status.label}</Badge>
        {#if a.headline}<strong>{a.headline}</strong>{/if}
      </div>
      <p class="summary">{a.summary}</p>
      {#if a.positives.length}
        <h3>{t('Povedlo se')}</h3>
        <ul>{#each a.positives as p, i (i)}<li>{p}</li>{/each}</ul>
      {/if}
      {#if a.concerns.length}
        <h3>{t('Na co si dát pozor')}</h3>
        <ul>{#each a.concerns as p, i (i)}<li>{p}</li>{/each}</ul>
      {/if}
      {#if a.tips.length}
        <h3>{t('Příště')}</h3>
        <ul>{#each a.tips as p, i (i)}<li>{p}</li>{/each}</ul>
      {/if}
      <div class="foot">
        <Button size="sm" variant="ghost" onclick={toggleSent}>{sent !== null ? t('Skrýt odeslaná data') : t('Co se poslalo do modelu')}</Button>
      </div>
      {#if sent !== null}<pre class="json">{sent}</pre>{/if}
    </div>
  {:else if data.configured}
    <p class="muted">
      {data.can_write
        ? t('Porovná trénink s podobnými za posledních 12 týdnů (tempo, tep, úseky, pocit, spánek a HRV) a napíše, co se povedlo a na co si příště dát pozor. Do modelu jdou čísla a to, co zapíšeš v „Jak to šlo“ a do hodinek (ne pocity z tabulky); žádný název ani poloha.')
        : t('K tréninku zatím rozbor není.')}
    </p>
  {:else}
    <p class="muted">
      {t('Rozbor tréninku od jazykového modelu: nejdřív nastav server modelu v')}
      <a href="/app/m/ai-analysis" onclick={link}>{t('AI rozboru')}</a>.
    </p>
  {/if}
  {#if error}<div class="msg"><Notice tone="bad">{error}</Notice></div>{/if}
  {#if busy}<p class="muted small">{t('Model píše rozbor, chvilku to trvá…')}</p>{/if}
</Card>

<style>
  .ins {
    display: grid;
    gap: var(--sp-2);
  }
  .head {
    display: flex;
    gap: var(--sp-2);
    align-items: center;
    flex-wrap: wrap;
  }
  .summary {
    margin: 0;
    white-space: pre-line;
  }
  h3 {
    margin: var(--sp-2) 0 0;
    font-size: var(--fs-sm);
    color: var(--text-2);
    font-weight: var(--fw-bold);
  }
  ul {
    margin: 0;
    padding-left: 1.2em;
    display: grid;
    gap: var(--sp-1);
  }
  .foot {
    margin-top: var(--sp-2);
  }
  .json {
    max-height: 360px;
    overflow: auto;
    font-size: var(--fs-sm);
    background: var(--surface-3);
    border-radius: var(--r-md);
    padding: var(--sp-3);
    margin: 0;
  }
  .muted {
    color: var(--text-2);
    margin: 0;
  }
  .small {
    font-size: var(--fs-sm);
    margin-top: var(--sp-2);
  }
  .msg {
    margin-top: var(--sp-3);
  }
</style>
