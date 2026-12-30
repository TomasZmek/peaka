<script lang="ts">
  // Krátké potvrzení akce dole na obrazovce s možností ji vrátit (#251), např. „Přesunuto · Zpět“.
  // Samo zmizí po `timeout` ms; najetí myší nebo fokus odpočet zastaví.
  import { onDestroy } from 'svelte';
  import { t } from '../i18n.svelte';
  import Icon from '../../components/Icon.svelte';
  let {
    message,
    note = '',
    tone = 'info',
    action = '',
    onaction,
    ondismiss,
    timeout = 8000,
  }: {
    message: string;
    note?: string;
    tone?: 'info' | 'ok' | 'warn' | 'bad';
    action?: string;
    onaction?: () => void;
    ondismiss: () => void;
    timeout?: number;
  } = $props();
  const ICON = { info: 'info', ok: 'circle-check', warn: 'triangle-alert', bad: 'circle-x' } as const;

  let timer: ReturnType<typeof setTimeout> | undefined;
  const start = () => {
    stop();
    if (timeout > 0) timer = setTimeout(ondismiss, timeout);
  };
  const stop = () => timer && clearTimeout(timer);
  start();
  onDestroy(stop);
</script>

<div class="toast" role={tone === 'bad' ? 'alert' : 'status'} onpointerenter={stop} onpointerleave={start} onfocusin={stop} onfocusout={start}>
  <span class={['ic', `tone-${tone}`]}><Icon name={ICON[tone]} size={18} /></span>
  <div class="body">
    <span>{message}</span>
    {#if note}<small>{note}</small>{/if}
  </div>
  {#if action && onaction}<button class="act" onclick={onaction}>{action}</button>{/if}
  <button class="x" aria-label={t('Zavřít')} onclick={ondismiss}><Icon name="x" size={16} /></button>
</div>

<style>
  .toast {
    position: fixed;
    left: 50%;
    bottom: calc(var(--sp-4) + env(safe-area-inset-bottom, 0px));
    transform: translateX(-50%);
    z-index: 60;
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    width: max-content;
    max-width: min(560px, calc(100vw - 2 * var(--sp-4)));
    padding: var(--sp-3) var(--sp-3) var(--sp-3) var(--sp-4);
    border-radius: var(--r-md);
    background: var(--text);
    color: var(--bg);
    box-shadow: var(--shadow-3);
    font-size: var(--fs-sm);
    animation: up 0.18s ease-out;
  }
  @keyframes up {
    from {
      opacity: 0;
      transform: translate(-50%, 8px);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .toast {
      animation: none;
    }
  }
  .ic {
    display: flex;
    flex: none;
  }
  .tone-ok {
    color: var(--ok);
  }
  .tone-warn {
    color: var(--warn);
  }
  .tone-bad {
    color: var(--bad);
  }
  .body {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  small {
    opacity: 0.8;
  }
  button {
    border: 0;
    background: none;
    color: inherit;
    font: inherit;
    cursor: pointer;
    border-radius: var(--r-xs);
  }
  .act {
    flex: none;
    padding: var(--sp-2) var(--sp-3);
    font-weight: var(--fw-semibold);
    color: var(--accent);
    min-height: 36px;
  }
  .x {
    display: flex;
    flex: none;
    padding: var(--sp-2);
    opacity: 0.7;
  }
  .act:hover,
  .x:hover {
    background: color-mix(in srgb, var(--bg) 14%, transparent);
  }
</style>
