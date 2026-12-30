<script lang="ts">
  // Upozornění (#236): info, ok, warn, bad nebo accent (výchozí); ikona podle tónu, volitelně nadpis a akce.
  import type { Snippet } from 'svelte';
  import Icon from '../../components/Icon.svelte';
  let { tone = 'info', title = '', icon = '', actions, children }: { tone?: 'info' | 'ok' | 'warn' | 'bad' | 'accent'; title?: string; icon?: string; actions?: Snippet; children?: Snippet } = $props();
  const ICON = { info: 'info', ok: 'circle-check', warn: 'triangle-alert', bad: 'circle-x', accent: 'info' } as const;
</script>

<div class={['notice', tone !== 'accent' && `notice-${tone}`]} role={tone === 'bad' ? 'alert' : undefined}>
  <span class={['ic', `tone-${tone}`]}><Icon name={icon || ICON[tone]} size={18} /></span>
  <div class="body">
    {#if title}<strong>{title}</strong>{/if}
    {@render children?.()}
  </div>
  {#if actions}<div class="act">{@render actions()}</div>{/if}
</div>

<style>
  .ic {
    display: flex;
    margin-top: 1px;
  }
  .tone-accent {
    color: var(--accent);
  }
  .body {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .act {
    display: flex;
    gap: var(--sp-2);
    flex-shrink: 0;
  }
</style>
