<script lang="ts">
  // Hlavička stránky (#236): nadpis, podtitul, volitelně odkaz zpět, nadtitul, ikona a akce vpravo.
  import type { Snippet } from 'svelte';
  import { link } from '../router.svelte';
  import Icon from '../../components/Icon.svelte';
  let {
    title,
    subtitle = '',
    eyebrow = '',
    back = null,
    icon,
    meta,
    actions,
    children,
  }: {
    title: string;
    subtitle?: string;
    eyebrow?: string;
    back?: { href: string; label: string } | null;
    icon?: Snippet;
    meta?: Snippet;
    actions?: Snippet;
    children?: Snippet;
  } = $props();
</script>

<header class="ph">
  {#if back}
    <a class="back" href={back.href} onclick={link}><Icon name="arrow-left" size={15} />{back.label}</a>
  {/if}
  <div class="main">
    {#if icon}<div class="ico">{@render icon()}</div>{/if}
    <div class="text">
      {#if eyebrow}<div class="eyebrow">{eyebrow}</div>{/if}
      <h1>{title}</h1>
      {#if meta}<div class="sub">{@render meta()}</div>{:else if subtitle}<p class="sub">{subtitle}</p>{/if}
    </div>
    {#if actions}<div class="actions">{@render actions()}</div>{/if}
  </div>
  {#if children}<div class="below">{@render children()}</div>{/if}
</header>

<style>
  .ph {
    margin-bottom: var(--sp-6);
  }
  .back {
    display: inline-flex;
    align-items: center;
    gap: var(--sp-1);
    margin-bottom: var(--sp-3);
    color: var(--muted);
    font-size: var(--fs-sm);
    font-weight: var(--fw-medium);
    text-decoration: none;
  }
  .back:hover {
    color: var(--text);
  }
  .main {
    display: flex;
    align-items: flex-start;
    gap: var(--sp-4);
    flex-wrap: wrap;
  }
  .ico {
    flex: none;
  }
  .text {
    flex: 1 1 320px;
    min-width: 0;
  }
  .eyebrow {
    margin-bottom: var(--sp-1);
    color: var(--muted);
    font-size: var(--fs-sm);
    font-weight: var(--fw-medium);
  }
  h1 {
    overflow-wrap: anywhere;
  }
  .sub {
    margin: var(--sp-2) 0 0;
    max-width: var(--prose-max);
    color: var(--muted);
    font-size: var(--fs-base);
  }
  .actions {
    display: flex;
    gap: var(--sp-2);
    align-items: center;
    flex-wrap: wrap;
  }
  .below {
    margin-top: var(--sp-4);
  }
</style>
