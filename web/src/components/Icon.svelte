<script lang="ts">
  // Ikona ze sady Lucide (#199); neznámé jméno = kroužek.
  import { ICONS } from '../lib/icons';
  let { name, size = 18 }: { name: string; size?: number } = $props();
</script>

<svg
  class="icon"
  width={size}
  height={size}
  viewBox="0 0 24 24"
  fill="none"
  stroke="currentColor"
  stroke-width="1.9"
  stroke-linecap="round"
  stroke-linejoin="round"
  aria-hidden="true">{@html ICONS[name] ?? ICONS['circle-dot']}</svg
>

<style>
  .icon {
    flex: none;
  }
</style>
