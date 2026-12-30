<script lang="ts">
  // Ukazatel (#236): popisek, velká hodnota s jednotkou, volitelný obsah (např. pruh plnění) a poznámka (tón ok/warn/bad/info).
  // V kartě (card) nebo bez ní uvnitř jiné karty (plain).
  import type { Snippet } from 'svelte';
  import { link } from '../router.svelte';
  let {
    label,
    value,
    unit = '',
    note = '',
    tone = '',
    size = 'md',
    plain = false,
    href = '',
    highlight = false,
    children,
  }: {
    label: string;
    value: string | number;
    unit?: string;
    note?: string;
    tone?: '' | 'ok' | 'warn' | 'bad' | 'info' | 'accent';
    size?: 'sm' | 'md' | 'lg';
    plain?: boolean;
    href?: string;
    highlight?: boolean;
    children?: Snippet;
  } = $props();
</script>

{#snippet body()}
  <span class="lbl">{label}</span>
  <span class="val num">{value}{#if unit}<small>{unit}</small>{/if}</span>
  {@render children?.()}
  {#if note}<span class={['note', tone && `tone-${tone}`]}>{note}</span>{/if}
{/snippet}
{#if href}
  <a {href} onclick={href.startsWith('/app') ? link : undefined} class={['stat', size, { card: !plain, plain, highlight }]}>{@render body()}</a>
{:else}
  <div class={['stat', size, { card: !plain, plain, highlight }]}>{@render body()}</div>
{/if}

<style>
  .stat {
    display: flex;
    flex-direction: column;
    gap: var(--sp-1);
    min-width: 0;
  }
  .card.stat {
    padding: var(--sp-4) var(--sp-5);
  }
  .highlight {
    border-color: var(--accent);
    box-shadow: 0 0 0 1px var(--accent);
  }
  .lbl {
    color: var(--muted);
    font-size: var(--fs-sm);
    font-weight: var(--fw-medium);
  }
  .val {
    font-size: var(--fs-2xl);
    font-weight: var(--fw-semibold);
    line-height: var(--lh-tight);
    letter-spacing: -0.01em;
    color: var(--text);
    overflow-wrap: anywhere;
  }
  .lg .val {
    font-size: var(--fs-3xl);
  }
  .sm .val {
    font-size: var(--fs-xl);
  }
  .val small {
    margin-left: 4px;
    font-family: var(--font);
    font-size: var(--fs-sm);
    font-weight: var(--fw-medium);
    color: var(--muted);
    letter-spacing: 0;
  }
  .note {
    color: var(--muted);
    font-size: var(--fs-sm);
  }
  .note.tone-ok,
  .note.tone-warn,
  .note.tone-bad,
  .note.tone-info {
    font-weight: var(--fw-semibold);
  }
  .note.tone-ok {
    color: var(--ok);
  }
  .note.tone-warn {
    color: var(--warn);
  }
  .note.tone-bad {
    color: var(--bad);
  }
  .note.tone-info {
    color: var(--info);
  }
  .tone-accent {
    color: var(--accent-strong);
    font-weight: var(--fw-semibold);
  }
</style>
