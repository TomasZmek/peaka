<script lang="ts" module>
  // AI rozbor (#249): zobrazení jednoho rozboru. Text je od modelu (nedůvěryhodný), jen se vypíše.
  export type Risk = { kind: string; level: 'low' | 'medium' | 'high'; text: string };
  export type Rec = { date: string; text: string };
  export type Analysis = { status: 'good' | 'ok' | 'caution' | 'warning'; headline: string; summary: string; risks: Risk[]; recommendations: Rec[] };
  export type Insight = { id: string; date: string; created_at: string; model: string; analysis: Analysis; input?: unknown };
</script>

<script lang="ts">
  import { Badge } from '../lib/ui';
  import { t } from '../lib/i18n.svelte';
  import { dayShort, dm } from '../lib/format';

  let { insight, compact = false }: { insight: Insight; compact?: boolean } = $props();

  const a = $derived(insight.analysis);
  const dated = $derived(a.recommendations.some((r) => r.date));
  const status = $derived(
    ({
      good: { tone: 'ok', icon: 'circle-check', label: t('Dobře') },
      ok: { tone: 'info', icon: 'circle-check', label: t('V pořádku') },
      caution: { tone: 'warn', icon: 'triangle-alert', label: t('Pozor') },
      warning: { tone: 'bad', icon: 'circle-x', label: t('Riziko') },
    } as const)[a.status] ?? { tone: 'info', icon: 'circle-check', label: t('V pořádku') },
  );
  const level = $derived({
    low: { tone: '' as const, label: t('nízké') },
    medium: { tone: 'warn' as const, label: t('střední') },
    high: { tone: 'bad' as const, label: t('vysoké') },
  });
  const kind = $derived<Record<string, string>>({
    overload: t('Přetížení'),
    illness: t('Nemoc'),
    sleep: t('Spánek'),
    undertraining: t('Málo tréninku'),
    injury: t('Zranění'),
    other: t('Jiné'),
  });
</script>

<div class="ins">
  <div class="head">
    <Badge tone={status.tone} icon={status.icon}>{status.label}</Badge>
    {#if a.headline}<strong>{a.headline}</strong>{/if}
  </div>
  <p class="summary">{a.summary}</p>

  {#if a.risks.length}
    <h3>{t('Rizika')}</h3>
    <ul class="list">
      {#each a.risks as r, i (i)}
        <li>
          <span class="tag"><Badge tone={level[r.level]?.tone ?? ''}>{kind[r.kind] ?? kind.other} · {level[r.level]?.label}</Badge></span>
          <span>{r.text}</span>
        </li>
      {/each}
    </ul>
  {/if}

  {#if a.recommendations.length && !compact}
    <h3>{t('Doporučení na další dny')}</h3>
    <ul class="list">
      {#each a.recommendations as r, i (i)}
        <li>
          <span class={['when', 'num', { dated }]}>{r.date ? `${dayShort(r.date)} ${dm(r.date)}` : '•'}</span>
          <span>{r.text}</span>
        </li>
      {/each}
    </ul>
  {/if}
</div>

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
  .list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    gap: var(--sp-2);
  }
  .list li {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: var(--sp-2);
    align-items: baseline;
  }
  .when.dated {
    min-width: 4.5em;
  }
  .when {
    color: var(--text-2);
    font-size: var(--fs-sm);
  }
</style>
