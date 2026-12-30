<script lang="ts">
  // Vlastní profilová fotka (#246): nahrání (JPEG, PNG, WebP, max. 5 MB) a odebrání. Server fotku
  // ořízne na čtverec, zmenší a odstraní z ní metadata (EXIF, poloha).
  import { Button, Notice } from '../lib/ui';
  import { t } from '../lib/i18n.svelte';
  import { upload, del, type Me } from '../lib/api';
  import Avatar from './Avatar.svelte';

  let { me }: { me: Me } = $props();
  let input = $state<HTMLInputElement>();
  let busy = $state(false);
  let error = $state('');

  async function pick() {
    const f = input?.files?.[0];
    if (!f) return;
    error = '';
    if (f.size > 5 * 1024 * 1024) {
      error = t('Fotka je větší než 5 MB.');
      return;
    }
    busy = true;
    try {
      const r = await upload<{ avatar: string | null }>('/api/v1/ucet/foto', f);
      me.avatar = r.avatar;
    } catch (e) {
      error = (e as Error).message;
    } finally {
      busy = false;
      if (input) input.value = '';
    }
  }
  async function remove() {
    busy = true;
    try {
      await del('/api/v1/ucet/foto');
      me.avatar = null;
    } catch (e) {
      error = (e as Error).message;
    } finally {
      busy = false;
    }
  }
</script>

<div class="row">
  <Avatar name={me.name} src={me.avatar} size={72} />
  <div class="side">
    <div class="acts">
      <Button size="sm" icon="upload" {busy} onclick={() => input?.click()}>{me.avatar ? t('Změnit fotku') : t('Nahrát fotku')}</Button>
      {#if me.avatar}<Button size="sm" variant="ghost" icon="trash-2" disabled={busy} onclick={remove}>{t('Odebrat')}</Button>{/if}
    </div>
    <p class="muted small">{t('JPEG, PNG nebo WebP do 5 MB. Ořízne se na čtverec a odstraní se z ní údaje o poloze a fotoaparátu. Vidí ji jen přihlášení.')}</p>
    <input bind:this={input} type="file" accept="image/jpeg,image/png,image/webp" hidden onchange={pick} />
  </div>
</div>
{#if error}<Notice tone="bad">{error}</Notice>{/if}

<style>
  .row {
    display: flex;
    align-items: center;
    gap: var(--sp-4);
    margin-bottom: var(--sp-3);
  }
  .acts {
    display: flex;
    flex-wrap: wrap;
    gap: var(--sp-2);
  }
  .small {
    font-size: var(--fs-sm);
    margin: var(--sp-2) 0 0;
  }
</style>
