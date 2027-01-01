<script lang="ts">
  // Štítek přes AI (#347): fotka nutriční tabulky (a přední strany) → návrh potraviny k ruční kontrole.
  // Fotky se v prohlížeči zmenší (nejvýš 1600 px, JPEG; tím zmizí i EXIF s polohou), pošlou se jen serveru modelu
  // z AI rozboru a Peaka je neukládá.
  import { t } from '../lib/i18n.svelte';
  import { post } from '../lib/api';
  import { Button, Notice } from '../lib/ui';
  import Icon from './Icon.svelte';

  export type LabelResult = { food: Record<string, unknown> & { name: string; brand: string; barcode: string; package_g: number | null; portions: { name: string; g: number }[] }; energy_kj: number | null; warnings: { message: string; fields: string[] }[] };
  let { barcode = '', onresult }: { barcode?: string; onresult: (r: LabelResult) => void } = $props();

  const SLOTS = $derived([
    { key: 'table', label: t('Nutriční tabulka'), hint: t('povinná, ostře a celá') },
    { key: 'front', label: t('Přední strana'), hint: t('volitelně, kvůli názvu a hmotnosti') },
  ]);
  let photos = $state<Record<string, string>>({});
  let busy = $state(false);
  let error = $state('');

  async function shrink(file: File): Promise<string> {
    const img = await createImageBitmap(file);
    const k = Math.min(1, 1600 / Math.max(img.width, img.height));
    const c = document.createElement('canvas');
    c.width = Math.round(img.width * k);
    c.height = Math.round(img.height * k);
    c.getContext('2d')!.drawImage(img, 0, 0, c.width, c.height);
    img.close();
    return c.toDataURL('image/jpeg', 0.85);
  }
  async function choose(key: string, e: Event) {
    const f = (e.currentTarget as HTMLInputElement).files?.[0];
    if (!f) return;
    error = '';
    try {
      photos = { ...photos, [key]: await shrink(f) };
    } catch {
      error = t('Fotku nejde načíst, zkus jinou.');
    }
  }
  async function read() {
    busy = true;
    error = '';
    try {
      const images = [photos.table, photos.front].filter(Boolean);
      onresult(await post<LabelResult>('/api/v1/jidlo/stitek', { images, barcode }));
      photos = {};
    } catch (e) {
      error = (e as Error).message;
    } finally {
      busy = false;
    }
  }
</script>

<div class="lr">
  <div class="slots">
    {#each SLOTS as s (s.key)}
      <label class={['slot', { on: photos[s.key] }]}>
        <input type="file" accept="image/*" capture="environment" onchange={(e) => choose(s.key, e)} />
        {#if photos[s.key]}
          <img src={photos[s.key]} alt={s.label} />
        {:else}
          <Icon name="camera" size={26} />
        {/if}
        <b>{s.label}</b>
        <small>{s.hint}</small>
      </label>
    {/each}
  </div>
  <p class="muted">{t('Fotky jdou jen na server modelu nastavený v AI rozboru a neukládají se. Hodnoty před uložením zkontroluj.')}</p>
  {#if error}<Notice tone="bad">{error}</Notice>{/if}
  <div class="row">
    <Button variant="primary" icon="sparkles" busy={busy} disabled={!photos.table || busy} onclick={read}>{busy ? t('Čtu štítek…') : t('Přečíst štítek')}</Button>
  </div>
</div>

<style>
  .lr {
    display: grid;
    gap: var(--sp-3);
  }
  .slots {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: var(--sp-3);
  }
  .slot {
    position: relative;
    display: grid;
    justify-items: center;
    align-content: center;
    gap: var(--sp-1);
    min-height: 150px;
    padding: var(--sp-3);
    border: 1px dashed var(--line-strong);
    border-radius: var(--r-lg);
    text-align: center;
    cursor: pointer;
    color: var(--muted);
  }
  .slot.on {
    border-style: solid;
    border-color: var(--accent);
  }
  .slot input {
    position: absolute;
    inset: 0;
    opacity: 0;
    cursor: pointer;
  }
  .slot img {
    max-width: 100%;
    max-height: 110px;
    border-radius: var(--r-sm);
    object-fit: contain;
  }
  .slot b {
    color: var(--text);
    font-size: var(--fs-sm);
  }
  .slot small {
    font-size: var(--fs-xs);
  }
  .muted {
    margin: 0;
    color: var(--muted);
    font-size: var(--fs-sm);
  }
  .row {
    display: flex;
    justify-content: flex-end;
  }
</style>
