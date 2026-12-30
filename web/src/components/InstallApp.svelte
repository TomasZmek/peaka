<script lang="ts">
  // Návod k instalaci Peaky na plochu telefonu (#256). Android a Chrome umí výzvu (tlačítko),
  // iPhone a iPad jen ručně přes Sdílet → Přidat na plochu.
  import { t } from '../lib/i18n.svelte';
  import { install } from '../lib/offline.svelte';
  import { Button, Notice } from '../lib/ui';
  import { link } from '../lib/router.svelte';

  let { canTokens = false }: { canTokens?: boolean } = $props();

  const ios = /iphone|ipad|ipod/i.test(navigator.userAgent) || (navigator.platform === 'MacIntel' && navigator.maxTouchPoints > 1);
  const secure = isSecureContext;
  async function run() {
    const p = install.prompt;
    if (!p) return;
    await p.prompt();
    await p.userChoice;
    install.prompt = null;
  }
</script>

<section class="card">
  <h2>{t('Aplikace na ploše')}</h2>
  {#if install.installed}
    <p class="msg-ok">{t('Peaka běží jako nainstalovaná aplikace.')}</p>
  {:else}
    <p class="muted">{t('Peaku si můžeš přidat na plochu telefonu nebo tabletu. Otevře se jako aplikace přes celou obrazovku, se spodní lištou, a Přehled i Kalendář ukáže i bez signálu.')}</p>
    {#if !secure}
      <Notice tone="warn">{t('Instalace potřebuje adresu s HTTPS (reverse proxy nebo Tailscale). Přes http:// v domácí síti ji prohlížeč nenabídne.')}</Notice>
    {/if}
    {#if install.prompt}
      <p><Button variant="primary" icon="smartphone" onclick={run}>{t('Nainstalovat')}</Button></p>
    {/if}
    <div class="how">
      <div class={{ cur: ios }}>
        <h3>iPhone, iPad</h3>
        <ol>
          <li>{t('Otevři Peaku v Safari.')}</li>
          <li>{t('Klepni na Sdílet (čtverec se šipkou).')}</li>
          <li>{t('Vyber Přidat na plochu a potvrď.')}</li>
        </ol>
      </div>
      <div class={{ cur: !ios }}>
        <h3>Android</h3>
        <ol>
          <li>{t('Otevři Peaku v Chromu.')}</li>
          <li>{t('Klepni na Nainstalovat výše, nebo v nabídce ⋮ vyber Přidat na plochu / Nainstalovat aplikaci.')}</li>
        </ol>
      </div>
    </div>
  {/if}
  <h3 class="w">{t('Widget na ploše')}</h3>
  <p class="muted">
    {t('Dnešní trénink, týden a regeneraci můžeš mít ve widgetu (Scriptable, Zkratky, widget v aplikaci Claude). Stačí mu token jen s oprávněním widget:read, který nic jiného neumí.')}
    {#if canTokens}<a href="/app/tokeny" onclick={link}>{t('Vytvořit token')}</a>{/if}
  </p>
</section>

<style>
  h2 {
    font-size: var(--fs-base);
    margin: 0 0 12px;
  }
  h3 {
    font-size: var(--fs-md);
    margin: 0 0 var(--sp-1);
  }
  section {
    margin-bottom: var(--gap);
  }
  .how {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(240px, 1fr));
    gap: var(--sp-3);
    margin-top: var(--sp-3);
  }
  .how > div {
    padding: var(--sp-3);
    border: 1px solid var(--line);
    border-radius: var(--r-md);
  }
  .how > .cur {
    border-color: var(--accent);
  }
  ol {
    margin: 0;
    padding-left: 1.2em;
    font-size: var(--fs-sm);
    color: var(--text-2);
  }
  .w {
    margin-top: var(--sp-4);
  }
  li + li {
    margin-top: 2px;
  }
</style>
