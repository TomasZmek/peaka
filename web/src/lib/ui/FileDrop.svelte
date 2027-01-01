<script lang="ts">
  // Oblast pro soubor (#373): přetažení myší (drag & drop) i kliknutí / výběr na telefonu.
  import Icon from '../../components/Icon.svelte';

  let {
    accept = '',
    multiple = false,
    disabled = false,
    label,
    hint = '',
    onfiles,
  }: { accept?: string; multiple?: boolean; disabled?: boolean; label: string; hint?: string; onfiles: (files: File[]) => void } = $props();

  let over = $state(false);
  let depth = 0;
  let input = $state<HTMLInputElement>();

  const hasFiles = (e: DragEvent) => Array.from(e.dataTransfer?.types ?? []).includes('Files');
  function give(list: FileList | null | undefined) {
    const files = Array.from(list ?? []);
    if (!files.length || disabled) return;
    onfiles(multiple ? files : files.slice(0, 1));
  }
  function enter(e: DragEvent) {
    if (!hasFiles(e)) return;
    e.preventDefault();
    depth++;
    over = !disabled;
  }
  function overZone(e: DragEvent) {
    if (!hasFiles(e)) return;
    e.preventDefault();
    if (e.dataTransfer) e.dataTransfer.dropEffect = disabled ? 'none' : 'copy';
  }
  function leave() {
    depth = Math.max(0, depth - 1);
    if (!depth) over = false;
  }
  function drop(e: DragEvent) {
    e.preventDefault();
    depth = 0;
    over = false;
    give(e.dataTransfer?.files);
  }
  function picked() {
    give(input?.files);
    if (input) input.value = '';
  }

  // soubor puštěný kousek vedle oblasti nesmí prohlížeč otevřít místo stránky
  $effect(() => {
    const stop = (e: DragEvent) => {
      if (hasFiles(e)) e.preventDefault();
    };
    window.addEventListener('dragover', stop);
    window.addEventListener('drop', stop);
    return () => {
      window.removeEventListener('dragover', stop);
      window.removeEventListener('drop', stop);
    };
  });
</script>

<label class={['drop', { over, disabled }]} ondragenter={enter} ondragover={overZone} ondragleave={leave} ondrop={drop}>
  <input bind:this={input} type="file" {accept} {multiple} {disabled} onchange={picked} />
  <Icon name="upload" size={26} />
  <b>{label}</b>
  {#if hint}<small>{hint}</small>{/if}
</label>

<style>
  .drop {
    position: relative;
    display: grid;
    justify-items: center;
    gap: var(--sp-1);
    padding: var(--sp-5) var(--sp-4);
    border: 2px dashed var(--line);
    border-radius: var(--r-lg);
    color: var(--muted);
    text-align: center;
    cursor: pointer;
    transition:
      border-color 0.15s,
      background 0.15s;
  }
  .drop:hover,
  .drop:focus-within {
    border-color: var(--accent);
  }
  .drop.over {
    border-color: var(--accent);
    border-style: solid;
    background: var(--accent-soft);
    color: var(--accent);
  }
  .drop.disabled {
    opacity: 0.6;
    cursor: progress;
  }
  .drop input {
    position: absolute;
    width: 1px;
    height: 1px;
    opacity: 0;
    pointer-events: none;
  }
  b {
    color: var(--text);
    font-weight: 600;
  }
  small {
    font-size: var(--fs-sm);
  }
</style>
