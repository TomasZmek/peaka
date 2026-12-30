<script lang="ts">
  // Karty Nastavení (#194): Moduly, Joby, Uživatelé, Tokeny, Audit podle oprávnění.
  import { link } from '../lib/router.svelte';
  import { isActive, settingsItems } from '../lib/nav.svelte';
  const tabs = $derived(settingsItems());
  import { t, ts } from '../lib/i18n.svelte';
</script>

{#if tabs.length > 1}
  <nav class="tabs" aria-label={t('Nastavení')}>
    {#each tabs as tab (tab.href)}
      <a href={tab.href} onclick={link} aria-current={isActive(tab.href) ? 'page' : undefined}>{ts(tab.label)}</a>
    {/each}
  </nav>
{/if}

<style>
  .tabs {
    display: flex;
    gap: 4px;
    flex-wrap: wrap;
    border-bottom: 1px solid var(--line);
    margin: 0 0 20px;
  }
  a {
    padding: 8px 12px;
    color: var(--text-2);
    text-decoration: none;
    font-size: var(--fs-md);
    font-weight: var(--fw-medium);
    border-bottom: 2px solid transparent;
    margin-bottom: -1px;
  }
  a:hover {
    color: var(--text);
  }
  a[aria-current='page'] {
    color: var(--accent-strong);
    border-bottom-color: var(--accent);
  }
</style>
