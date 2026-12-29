<script lang="ts">
  // Prázdný stav (#236): ikona, krátký nadpis, vysvětlení co dělat a volitelná akce.
  import type { Snippet } from 'svelte';
  import Icon from '../../components/Icon.svelte';
  let { icon = 'inbox', title, compact = false, action, children }: { icon?: string; title: string; compact?: boolean; action?: Snippet; children?: Snippet } = $props();
</script>

<div class={['empty', { compact }]}>
  <span class="ic"><Icon name={icon} size={compact ? 18 : 22} /></span>
  <strong>{title}</strong>
  {#if children}<p>{@render children()}</p>{/if}
  {#if action}<div class="act">{@render action()}</div>{/if}
</div>

<style>
  .empty {
    display: flex;
    flex-direction: column;
    align-items: center;
    text-align: center;
    gap: var(--sp-2);
    padding: var(--sp-8) var(--sp-4);
    color: var(--text-2);
  }
  .compact {
    padding: var(--sp-4);
  }
  .ic {
    display: grid;
    place-items: center;
    width: 44px;
    height: 44px;
    border-radius: var(--r-full);
    background: var(--surface-3);
    color: var(--muted);
  }
  .compact .ic {
    width: 34px;
    height: 34px;
  }
  p {
    max-width: 52ch;
    color: var(--muted);
    font-size: var(--fs-md);
  }
  .act {
    margin-top: var(--sp-2);
  }
</style>
