<script lang="ts">
  // Odkazy modulů patřící ke stránce jádra (#194): Import souboru u Aktivit, AI převod v Kalendáři, Příprava u Závodů.
  import { link } from '../lib/router.svelte';
  import { ts } from '../lib/i18n.svelte';
  import { pageLinks } from '../lib/nav.svelte';
  let { parent }: { parent: string } = $props();
  const links = $derived(pageLinks(parent));
</script>

{#each links as l (l.href)}
  <a class="btn" href={l.href} onclick={l.legacy ? undefined : link}>{ts(l.label)}</a>
{/each}
