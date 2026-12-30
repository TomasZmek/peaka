<script lang="ts">
  // Pole formuláře (#236): popisek, ovládací prvek (input/select/textarea s třídou .input), nápověda nebo chyba.
  import type { Snippet } from 'svelte';
  let { label, hint = '', error = '', required = false, wide = false, children }: { label: string; hint?: string; error?: string; required?: boolean; wide?: boolean; children: Snippet } = $props();
</script>

<label class={['f', { wide }]}>
  <span>{label}{#if required}<span class="req" aria-hidden="true"> *</span>{/if}</span>
  {@render children()}
  {#if error}<span class="error" role="alert">{error}</span>{:else if hint}<span class="hint">{hint}</span>{/if}
</label>

<style>
  .wide {
    grid-column: 1 / -1;
  }
  .req {
    color: var(--bad);
  }
</style>
