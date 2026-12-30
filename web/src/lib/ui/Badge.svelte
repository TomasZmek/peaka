<script lang="ts">
  // Štítek (#236): stav nebo kategorie. Tón nese význam jen spolu s textem, nikdy sám.
  import type { Snippet } from 'svelte';
  import Icon from '../../components/Icon.svelte';
  let { tone = '', icon = '', dot = false, children }: { tone?: '' | 'accent' | 'info' | 'ok' | 'warn' | 'bad'; icon?: string; dot?: boolean; children: Snippet } = $props();
</script>

<span class={['badge', tone && `badge-${tone}`]}>
  {#if dot}<span class="dot" aria-hidden="true"></span>{:else if icon}<Icon name={icon} size={12} />{/if}{@render children()}
</span>

<style>
  .dot {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: currentColor;
  }
</style>
