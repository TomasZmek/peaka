<script lang="ts">
  import { locale } from '../../lib/i18n.svelte';
  import { get, put, post, del } from '../../lib/api';
  import { dm } from '../../lib/format';

  type Item = { date: string; text: string; status: 'ok' | 'review' | 'waiting'; name: string; reason: string; parser_reason: string; lines: string[] };
  type Data = { key: { tail: string; saved: number } | null; other_key: boolean; model: string; waiting: number; items: Item[]; can_write: boolean };

  let data = $state<Data | null>(null);
  let error = $state('');
  let reload = $state(0);
  $effect(() => {
    void reload;
    get<Data>('/m/plan-ai/data')
      .then((d) => ((data = d), (error = '')))
      .catch((e) => (error = e.message));
  });

  let key = $state('');
  let busy = $state(false);
  let msg = $state('');
  let msgBad = $state(false);

  function say(text: string, bad = false) {
    msg = text;
    msgBad = bad;
  }

  async function save(e: SubmitEvent) {
    e.preventDefault();
    busy = true;
    say('Ověřuji klíč u OpenAI…');
    try {
      data = await put<Data>('/m/plan-ai/klic', { key });
      key = '';
      say('Klíč funguje a je uložený. Převod běží na pozadí, za chvíli obnov stránku.');
    } catch (err) {
      say((err as Error).message, true);
    }
    busy = false;
  }

  async function remove() {
    if (!confirm('Smazat uložený klíč k OpenAI? AI převod pak přestane fungovat.')) return;
    try {
      data = await del<Data>('/m/plan-ai/klic');
      say('Klíč je smazaný. Nezapomeň ho zrušit i na platform.openai.com, pokud ho už nepotřebuješ.');
    } catch (err) {
      say((err as Error).message, true);
    }
  }

  async function runNow() {
    busy = true;
    say('Převádím…');
    try {
      const r = await post<{ message: string }>('/m/plan-ai/prevest');
      say(r.message);
      reload++;
    } catch (err) {
      say((err as Error).message, true);
    }
    busy = false;
  }

  const saved = (t: number) => new Date(t * 1000).toLocaleDateString(locale());
  const label = { ok: 'převedeno', review: 'ke kontrole', waiting: 'čeká' } as const;
</script>

<header class="head">
  <h1>Převod plánu přes AI</h1>
  <p class="muted">
    Běhy, které lokální převod nezvládne (stav „ke kontrole“), převede OpenAI. Do modelu jde jen text plánu, nic dalšího.
    Bez tvého klíče modul nic nedělá.
  </p>
</header>

{#if error}
  <div class="card err">Stránku nejde načíst: {error}</div>
{/if}

{#if data}
  <section class="card">
    <h2>Klíč k OpenAI</h2>
    {#if data.key}
      <p>Uložený klíč <code>{data.key.tail}</code> (od {saved(data.key.saved)}), model <b>{data.model}</b>.</p>
      {#if data.can_write}
        <p class="row">
          <button class="btn" onclick={runNow} disabled={busy}>Převést teď</button>
          <button class="link" onclick={remove} disabled={busy}>Smazat klíč</button>
        </p>
      {/if}
    {:else}
      {#if data.other_key}
        <p class="muted">Klíč zadal jiný uživatel, převod na pozadí běží s ním. Svůj klíč zadávat nemusíš.</p>
      {/if}
      {#if data.can_write}
        <ol class="steps">
          <li>Přihlas se na <a href="https://platform.openai.com/api-keys" target="_blank" rel="noopener noreferrer">platform.openai.com/api-keys</a> a vytvoř nový klíč (Create new secret key), třeba s názvem „Peaka“.</li>
          <li>V Billing → Limits si nastav měsíční limit útraty. Jeden převod stojí zlomek centu, běží jen u běhů, které lokální převod nezvládne.</li>
          <li>Klíč vlož sem. Peaka ho ověří u OpenAI a uloží jen k tvému účtu; zpátky se ukazuje jen jeho konec.</li>
        </ol>
        <form class="row" onsubmit={save}>
          <input class="input" type="password" autocomplete="off" spellcheck="false" placeholder="sk-…" bind:value={key} disabled={busy} aria-label="Klíč k OpenAI" />
          <button class="btn" type="submit" disabled={busy || !key.trim()}>Ověřit a uložit</button>
        </form>
      {:else}
        <p class="muted">Klíč může zadat jen uživatel s právem zápisu do tohoto modulu.</p>
      {/if}
    {/if}
    {#if msg}
      <p class={msgBad ? 'bad' : 'good'} aria-live="polite">{msg}</p>
    {/if}
  </section>

  <section class="card">
    <h2>Běhy ke kontrole za poslední týden a dál</h2>
    {#if data.items.length}
      <table class="table">
        <thead><tr><th>Den</th><th>Plán</th><th>Výsledek</th></tr></thead>
        <tbody>
          {#each data.items as it, i (i)}
            <tr>
              <td>{dm(it.date)}</td>
              <td>
                <div class="plan">{it.text}</div>
                <div class="muted small">Lokální převod: {it.parser_reason}</div>
              </td>
              <td>
                <span class="tag {it.status}">{label[it.status]}</span>
                {#if it.status === 'ok'}
                  <b>{it.name}</b>
                  <ul class="lines">
                    {#each it.lines as l, j (j)}<li>{l}</li>{/each}
                  </ul>
                {:else if it.reason}
                  <div class="small">{it.reason}</div>
                {/if}
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    {:else}
      <p class="muted">Nic ke kontrole: lokální převod zvládl všechny běhy.</p>
    {/if}
  </section>
{/if}

<style>
  section + section {
    margin-top: 16px;
  }
  .row {
    display: flex;
    gap: 8px;
    align-items: center;
    flex-wrap: wrap;
  }
  .row input {
    flex: 1;
    min-width: 220px;
  }
  .steps {
    padding-left: 18px;
  }
  .plan {
    white-space: pre-wrap;
  }
  .lines {
    margin: 4px 0 0;
    padding-left: 16px;
  }
  .tag {
    display: inline-block;
    font-size: 0.8em;
    padding: 1px 6px;
    border-radius: 6px;
    background: var(--line);
    margin-right: 4px;
  }
  .tag.ok {
    background: color-mix(in srgb, var(--good, #15803d) 20%, transparent);
  }
  .tag.review {
    background: color-mix(in srgb, var(--warn, #b45309) 20%, transparent);
  }
  .bad {
    color: var(--bad, #b91c1c);
  }
  .good {
    color: var(--good, #15803d);
  }
</style>
