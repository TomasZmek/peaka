<script lang="ts">
  // Čtečka čárových kódů fotoaparátem (#346). Nativní BarcodeDetector (Android, Chrome); kde není (iPhone, Firefox),
  // načte se až při prvním použití zxing-wasm, jehož wasm servíruje Peaka sama (žádné CDN). Obraz z kamery
  // nikam neodchází, čte se v prohlížeči. Kamera chce HTTPS (nebo localhost); bez ní jde kód opsat.
  import { onDestroy } from 'svelte';
  import { t } from '../lib/i18n.svelte';
  import { Button, Notice } from '../lib/ui';

  let { ondetect }: { ondetect: (code: string) => void } = $props();

  let video = $state<HTMLVideoElement>();
  let error = $state('');
  let running = $state(false);
  let manual = $state('');
  let stream: MediaStream | null = null;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let stopped = false;

  type Detect = (v: HTMLVideoElement) => Promise<string | null>;
  const valid = (s: string) => /^\d{8}$|^\d{12,14}$/.test(s);

  async function detector(): Promise<Detect> {
    const BD = (window as unknown as { BarcodeDetector?: { new (o: { formats: string[] }): { detect(v: HTMLVideoElement): Promise<{ rawValue: string }[]> }; getSupportedFormats?: () => Promise<string[]> } }).BarcodeDetector;
    if (BD) {
      const want = ['ean_13', 'ean_8', 'upc_a', 'upc_e'];
      const have = (await BD.getSupportedFormats?.()) ?? want;
      const formats = want.filter((f) => have.includes(f));
      if (formats.length) {
        const d = new BD({ formats });
        return async (v) => (await d.detect(v)).map((x) => x.rawValue).find(valid) ?? null;
      }
    }
    const [{ readBarcodes, prepareZXingModule }, { default: wasm }] = await Promise.all([import('zxing-wasm/reader'), import('zxing-wasm/reader/zxing_reader.wasm?url')]);
    prepareZXingModule({ overrides: { locateFile: (path: string, prefix: string) => (path.endsWith('.wasm') ? wasm : prefix + path) } });
    const canvas = document.createElement('canvas');
    const ctx = canvas.getContext('2d', { willReadFrequently: true })!;
    return async (v) => {
      // střed obrazu, zmenšený: rychlejší a kód bývá uprostřed
      const w = Math.min(v.videoWidth, 960);
      const h = Math.round((v.videoHeight / v.videoWidth) * w);
      if (!w || !h) return null;
      canvas.width = w;
      canvas.height = h;
      ctx.drawImage(v, 0, 0, w, h);
      const res = await readBarcodes(ctx.getImageData(0, 0, w, h), { formats: ['EANUPC'], tryHarder: true, maxNumberOfSymbols: 1 });
      return res.map((r) => r.text).find(valid) ?? null;
    };
  }

  async function start() {
    error = '';
    if (!navigator.mediaDevices?.getUserMedia) {
      error = t('Fotoaparát jde použít jen přes HTTPS. Kód můžeš opsat.');
      return;
    }
    try {
      stream = await navigator.mediaDevices.getUserMedia({ video: { facingMode: { ideal: 'environment' }, width: { ideal: 1280 }, height: { ideal: 720 } }, audio: false });
      if (stopped) return stop();
      video!.srcObject = stream;
      await video!.play();
      running = true;
      const detect = await detector();
      const loop = async () => {
        if (stopped || !video) return;
        try {
          const code = video.readyState >= 2 ? await detect(video) : null;
          if (code) {
            navigator.vibrate?.(60);
            stop();
            ondetect(code);
            return;
          }
        } catch {
          /* snímek nejde přečíst, zkusí se další */
        }
        timer = setTimeout(loop, 200);
      };
      loop();
    } catch (e) {
      const name = (e as DOMException).name;
      error = name === 'NotAllowedError' ? t('Přístup k fotoaparátu je zakázaný. Povol ho v prohlížeči, nebo kód opiš.') : name === 'NotFoundError' ? t('Fotoaparát se nenašel. Kód můžeš opsat.') : t('Fotoaparát nejde spustit: {chyba}', { chyba: (e as Error).message });
      stop();
    }
  }

  function stop() {
    stopped = true;
    clearTimeout(timer);
    stream?.getTracks().forEach((tr) => tr.stop());
    stream = null;
    running = false;
  }

  $effect(() => {
    if (video) start();
  });
  onDestroy(stop);

  function submit(e: SubmitEvent) {
    e.preventDefault();
    const c = manual.replace(/\s/g, '');
    if (valid(c)) {
      stop();
      ondetect(c);
    } else error = t('Čárový kód má 8, 12, 13 nebo 14 číslic.');
  }
</script>

<div class="scan">
  <div class={["view", { off: !running }]}>
    <!-- svelte-ignore a11y_media_has_caption -->
    <video bind:this={video} playsinline muted></video>
    <span class="frame" aria-hidden="true"></span>
  </div>
  {#if running}<p class="hint">{t('Namiř fotoaparát na čárový kód.')}</p>{/if}
  {#if error}<Notice tone="warn">{error}</Notice>{/if}
  <form onsubmit={submit} class="manual">
    <input class="input" inputmode="numeric" autocomplete="off" placeholder={t('nebo opiš číslo pod kódem')} bind:value={manual} aria-label={t('Čárový kód')} />
    <Button type="submit">{t('Hledat')}</Button>
  </form>
</div>

<style>
  .scan {
    display: grid;
    gap: var(--sp-3);
  }
  .view {
    position: relative;
    aspect-ratio: 4 / 3;
    border-radius: var(--r-lg);
    overflow: hidden;
    background: #000;
  }
  .view.off {
    aspect-ratio: 4 / 1;
  }
  video {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .frame {
    position: absolute;
    inset: 30% 12%;
    border: 2px solid rgb(255 255 255 / 0.9);
    border-radius: var(--r-md);
    box-shadow: 0 0 0 100vmax rgb(0 0 0 / 0.35);
  }
  .off .frame {
    display: none;
  }
  .hint {
    margin: 0;
    color: var(--muted);
    font-size: var(--fs-sm);
    text-align: center;
  }
  .manual {
    display: flex;
    gap: var(--sp-2);
  }
</style>
