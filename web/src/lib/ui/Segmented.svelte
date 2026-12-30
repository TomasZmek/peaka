<script lang="ts" generics="T extends string | number">
  // Přepínač jedné volby (#236); ikona z Lucide (icon) nebo vlastní cesta SVG 24×24 (path): filtry (typ aktivity, rok), režim zobrazení. Nahrazuje řadu tlačítek.
  import Icon from '../../components/Icon.svelte';
  let { options, value = $bindable(), label, onchange }: { options: { value: T; label: string; icon?: string; path?: string }[]; value: T; label: string; onchange?: (v: T) => void } = $props();
</script>

<div class="seg" role="radiogroup" aria-label={label}>
  {#each options as o (o.value)}
    <button
      type="button"
      role="radio"
      aria-checked={o.value === value}
      class={{ on: o.value === value }}
      onclick={() => {
        value = o.value;
        onchange?.(o.value);
      }}>{#if o.icon}<Icon name={o.icon} size={15} />{:else if o.path}<svg class="p" viewBox="0 0 24 24" aria-hidden="true"><path d={o.path} /></svg>{/if}{o.label}</button
    >
  {/each}
</div>

<style>
  .seg {
    display: inline-flex;
    flex-wrap: wrap;
    gap: 2px;
    padding: 3px;
    border-radius: var(--r-sm);
    background: var(--surface-3);
    border: 1px solid var(--line);
  }
  button {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-height: 30px;
    padding: 0 var(--sp-3);
    border: 0;
    border-radius: 7px;
    background: transparent;
    color: var(--text-2);
    font-size: var(--fs-sm);
    font-weight: var(--fw-semibold);
    cursor: pointer;
    transition:
      background var(--dur) var(--ease),
      color var(--dur) var(--ease);
  }
  button:hover {
    color: var(--text);
  }
  .p {
    width: 15px;
    height: 15px;
    fill: none;
    stroke: currentColor;
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .on {
    background: var(--surface);
    color: var(--text);
    box-shadow: var(--shadow-2);
  }
</style>
