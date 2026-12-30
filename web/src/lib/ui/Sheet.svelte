<script lang="ts">
  // Spodní list (#256): na telefonu vyjede zespodu na dosah palce, na širší obrazovce je to dialog uprostřed.
  // Zavře ho Escape, klepnutí mimo list nebo stažení listu dolů za úchyt.
  import type { Snippet } from 'svelte';
  import { t } from '../i18n.svelte';
  import Icon from '../../components/Icon.svelte';
  let { open = $bindable(false), title, onclose, children }: { open?: boolean; title: string; onclose?: () => void; children: Snippet } = $props();
  const close = () => {
    open = false;
    onclose?.();
  };

  let dlg = $state<HTMLDialogElement>();
  $effect(() => {
    if (!dlg) return;
    if (open && !dlg.open) dlg.showModal();
    else if (!open && dlg.open) dlg.close();
  });

  // stažení dolů: list jde za prstem, nad 80 px se zavře
  let startY = 0;
  let dy = $state(0);
  let dragging = false;
  function down(e: PointerEvent) {
    dragging = true;
    startY = e.clientY;
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  }
  function move(e: PointerEvent) {
    if (dragging) dy = Math.max(0, e.clientY - startY);
  }
  function up() {
    if (!dragging) return;
    dragging = false;
    if (dy > 80) close();
    dy = 0;
  }
</script>

<dialog
  bind:this={dlg}
  class="sheet"
  aria-label={title}
  onclose={close}
  onclick={(e) => e.target === dlg && close()}
  style:transform={dy ? `translateY(${dy}px)` : undefined}
>
  <div class="grip" role="presentation" onpointerdown={down} onpointermove={move} onpointerup={up} onpointercancel={up}><span></span></div>
  <header>
    <h2>{title}</h2>
    <button class="x" aria-label={t('Zavřít')} onclick={close}><Icon name="x" size={18} /></button>
  </header>
  <div class="body">{@render children()}</div>
</dialog>

<style>
  .sheet {
    border: 1px solid var(--line);
    border-radius: var(--r-xl);
    background: var(--surface);
    color: var(--text);
    padding: 0 var(--sp-4) var(--sp-4);
    width: min(440px, calc(100vw - 2 * var(--sp-4)));
    max-height: min(80vh, 720px);
    box-shadow: var(--shadow-3);
  }
  .sheet::backdrop {
    background: rgb(15 23 42 / 0.45);
  }
  .grip {
    display: none;
    justify-content: center;
    padding: var(--sp-2) 0 var(--sp-1);
    touch-action: none;
    cursor: grab;
  }
  .grip span {
    width: 40px;
    height: 5px;
    border-radius: 3px;
    background: var(--line);
  }
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--sp-2);
    padding: var(--sp-3) 0 var(--sp-2);
  }
  h2 {
    margin: 0;
    font-size: var(--fs-lg);
  }
  .x {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 44px;
    height: 44px;
    margin-right: calc(-1 * var(--sp-2));
    border: 0;
    border-radius: 50%;
    background: none;
    color: var(--muted);
    cursor: pointer;
  }
  .x:hover {
    background: var(--line-soft);
    color: var(--text);
  }
  .body {
    overflow-y: auto;
  }
  @media (max-width: 860px) {
    .sheet[open] {
      margin: auto 0 0;
      width: 100%;
      max-width: 100%;
      max-height: 85vh;
      border-radius: var(--r-xl) var(--r-xl) 0 0;
      border-bottom: 0;
      padding-bottom: calc(var(--sp-4) + env(safe-area-inset-bottom, 0px));
      animation: up 0.2s ease-out;
    }
    .grip {
      display: flex;
    }
    header {
      padding-top: 0;
    }
  }
  @keyframes up {
    from {
      transform: translateY(40%);
      opacity: 0.6;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .sheet[open] {
      animation: none;
    }
  }
</style>
