<script lang="ts">
  // Zástupný blok při načítání (#236). lines = počet řádků textu, jinak blok width × height.
  let { width = '100%', height = '1em', lines = 0 }: { width?: string; height?: string; lines?: number } = $props();
</script>

{#if lines}
  <div class="lines" aria-hidden="true">
    {#each Array(lines) as _, i (i)}<span class="skeleton" style:width={i === lines - 1 ? '60%' : '100%'} style:height="0.9em"></span>{/each}
  </div>
{:else}
  <span class={['skeleton', { block: height !== '1em' }]} style:width style:height aria-hidden="true"></span>
{/if}

<style>
  .block {
    border-radius: var(--r-lg);
  }
  .lines {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
</style>
