<script lang="ts">
  // Profilová fotka účtu (#246), bez fotky iniciála. Fotka je dekorace vedle jména, proto prázdný alt.
  let { name, src = null, size = 30 }: { name: string; src?: string | null; size?: number } = $props();
  let broken = $state(false);
</script>

<span class="avatar" style:width={`${size}px`} style:height={`${size}px`} style:font-size={`${Math.round(size * 0.45)}px`} aria-hidden="true">
  {#if src && !broken}
    <img {src} alt="" width={size} height={size} loading="lazy" onerror={() => (broken = true)} />
  {:else}
    {name.slice(0, 1).toUpperCase()}
  {/if}
</span>

<style>
  .avatar {
    flex: none;
    border-radius: 50%;
    background: var(--accent-soft);
    color: var(--accent-strong);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    font-weight: var(--fw-bold);
    overflow: hidden;
  }
  img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }
</style>
