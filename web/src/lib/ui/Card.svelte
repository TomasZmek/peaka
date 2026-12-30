<script lang="ts">
  // Karta (#236): bílá plocha s okrajem. Volitelně nadpis, podtitul a akce v hlavičce; flush = bez vnitřního okraje
  // (tabulka, seznam, mapa až k okraji).
  import type { Snippet } from 'svelte';
  let {
    title = '',
    sub = '',
    flush = false,
    tag = 'section',
    class: cls = '',
    actions,
    children,
  }: {
    title?: string;
    sub?: string;
    flush?: boolean;
    tag?: 'section' | 'div' | 'article';
    class?: string;
    actions?: Snippet;
    children?: Snippet;
  } = $props();
</script>

<svelte:element this={tag} class={['card', { 'card-flush': flush }, cls]}>
  {#if title || actions}
    <div class={['card-head', { pad: flush }]}>
      <div>
        {#if title}<h2>{title}</h2>{/if}
        {#if sub}<p class="sub">{sub}</p>{/if}
      </div>
      {#if actions}<div class="actions">{@render actions()}</div>{/if}
    </div>
  {/if}
  {@render children?.()}
</svelte:element>

<style>
  .pad {
    padding: var(--sp-5) var(--sp-5) 0;
  }
</style>
