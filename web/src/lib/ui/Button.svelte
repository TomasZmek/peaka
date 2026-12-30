<script lang="ts">
  // Tlačítko (#236): primary (hlavní akce, nejvýš jedna na obrazovce), secondary, ghost, danger; velikost md/sm.
  // S href se vykreslí jako odkaz (interní /app/… přes router).
  import type { Snippet } from 'svelte';
  import type { HTMLButtonAttributes } from 'svelte/elements';
  import { link } from '../router.svelte';
  import Icon from '../../components/Icon.svelte';
  let {
    variant = 'secondary',
    size = 'md',
    icon = '',
    href = '',
    label = '',
    busy = false,
    children,
    ...rest
  }: {
    variant?: 'primary' | 'secondary' | 'ghost' | 'danger';
    size?: 'md' | 'sm';
    icon?: string;
    href?: string;
    /** text pro čtečky, když má tlačítko jen ikonu */
    label?: string;
    busy?: boolean;
    children?: Snippet;
  } & HTMLButtonAttributes = $props();
  const cls = $derived(['btn', variant !== 'secondary' && `btn-${variant}`, size === 'sm' && 'btn-sm', !children && icon && 'btn-icon', rest.class]);
</script>

{#if href}
  <a class={cls} {href} onclick={href.startsWith('/app') ? link : undefined} aria-label={label || undefined} title={label || undefined}>
    {#if icon}<Icon name={icon} size={size === 'sm' ? 15 : 17} />{/if}{@render children?.()}
  </a>
{:else}
  <button type="button" {...rest} class={cls} disabled={rest.disabled || busy} aria-busy={busy || undefined} aria-label={label || undefined} title={label || undefined}>
    {#if busy}<span class="spin" aria-hidden="true"></span>{:else if icon}<Icon name={icon} size={size === 'sm' ? 15 : 17} />{/if}{@render children?.()}
  </button>
{/if}

<style>
  .spin {
    width: 14px;
    height: 14px;
    border-radius: 50%;
    border: 2px solid currentColor;
    border-right-color: transparent;
    animation: spin 0.7s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>
