<script lang="ts">
  import { t } from '../lib/i18n.svelte';
  import { link } from '../lib/router.svelte';
</script>

<h1>{t('Stránka nenalezena')}</h1>
<p class="muted">{t('Tahle stránka v nové aplikaci (zatím) není.')}</p>
<a class="btn" href="/app/" onclick={link}>{t('Zpět na přehled')}</a>
