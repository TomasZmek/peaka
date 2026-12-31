<script lang="ts">
  // AI rozbor tréninku (#249): poslední rozbor, nastavení serveru modelu, náhled dat a historie.
  import { Badge, Button, Card, Empty, Field, Notice, PageHeader, Segmented, Skeleton } from '../../lib/ui';
  import { locale, t, ts } from '../../lib/i18n.svelte';
  import { get, put, post, del } from '../../lib/api';
  import { dm } from '../../lib/format';
  import AiInsight, { type Insight } from '../../components/AiInsight.svelte';

  type Conf = { base: string; model: string; lang: string; key_tail: string; external: boolean };
  type HistoryItem = { id: string; date: string; status: string; headline: string };
  type Data = { conf: Conf | null; other_conf: boolean; openai_key_tail: string; latest: Insight | null; history: HistoryItem[]; can_write: boolean };

  const OPENAI = 'https://api.openai.com/v1';
  const presets = {
    openai: { base: OPENAI, model: 'gpt-4.1-mini' },
    ollama: { base: 'http://ollama:11434/v1', model: 'llama3.1:8b' },
  };

  let data = $state<Data | null>(null);
  let error = $state('');
  $effect(() => {
    get<Data>('/m/ai-analysis/data')
      .then((d) => ((data = d), (error = ''), (shown = d.latest)))
      .catch((e) => (error = e.message));
  });

  let shown = $state<Insight | null>(null);
  let sent = $state<string | null>(null);
  let preview = $state<string | null>(null);

  // formulář nastavení
  let editing = $state(false);
  let kind = $state<'openai' | 'ollama'>('openai');
  let base = $state(presets.openai.base);
  let model = $state(presets.openai.model);
  let key = $state('');
  // s uloženým klíčem k OpenAI (#307) se pole klíče ukáže až na „Použít jiný klíč“ (#313)
  let otherKey = $state(false);
  const savedKey = $derived(kind === 'openai' && !!data?.openai_key_tail && !otherKey);
  let busy = $state(false);
  let msg = $state('');
  let msgBad = $state(false);

  function say(text: string, bad = false) {
    msg = text;
    msgBad = bad;
  }

  function pick(k: 'openai' | 'ollama') {
    base = presets[k].base;
    model = presets[k].model;
  }

  function edit() {
    if (data?.conf) {
      base = data.conf.base;
      model = data.conf.model;
      kind = data.conf.base === OPENAI ? 'openai' : 'ollama';
    }
    key = '';
    editing = true;
    msg = '';
  }

  async function save(e: SubmitEvent) {
    e.preventDefault();
    busy = true;
    say(t('Ověřuji spojení se serverem modelu…'));
    try {
      const body: { base: string; model: string; key?: string } = { base, model };
      const savedOpenAi = kind === 'openai' && !!data?.openai_key_tail;
      if (key.trim() || (!savedOpenAi && (!data?.conf?.key_tail || data.conf.base !== base.trim().replace(/\/+$/, '')))) body.key = key;
      data = await put<Data>('/m/ai-analysis/nastaveni', body);
      key = '';
      otherKey = false;
      editing = false;
      say(t('Spojení funguje a nastavení je uložené. Rozbor teď spustíš tlačítkem Analyzovat teď, jinak proběhne jednou týdně sám.'));
    } catch (err) {
      say(ts((err as Error).message), true);
    }
    busy = false;
  }

  async function remove() {
    if (!confirm(t('Vypnout AI rozbor a smazat uložený server? Uložené rozbory i tvůj klíč k OpenAI zůstanou.'))) return;
    try {
      data = await del<Data>('/m/ai-analysis/nastaveni');
      say(t('AI rozbor je vypnutý, do modelu se nic dalšího neposílá.'));
    } catch (err) {
      say(ts((err as Error).message), true);
    }
  }

  async function runNow() {
    busy = true;
    say(t('Model rozebírá data, lokální model může potřebovat i pár minut…'));
    try {
      data = await post<Data>('/m/ai-analysis/analyzovat');
      shown = data.latest;
      sent = null;
      say('');
    } catch (err) {
      say(ts((err as Error).message), true);
    }
    busy = false;
  }

  async function open(id: string) {
    try {
      shown = await get<Insight>(`/m/ai-analysis/rozbor/${encodeURIComponent(id)}`);
      sent = null;
    } catch (err) {
      say(ts((err as Error).message), true);
    }
  }

  async function toggleSent() {
    if (sent !== null) return (sent = null);
    if (!shown) return;
    const full = shown.input ? shown : await get<Insight>(`/m/ai-analysis/rozbor/${encodeURIComponent(shown.id)}`);
    sent = JSON.stringify(full.input ?? null, null, 2);
  }

  async function togglePreview() {
    if (preview !== null) return (preview = null);
    try {
      preview = JSON.stringify(await get<unknown>('/m/ai-analysis/nahled'), null, 2);
    } catch (err) {
      say(ts((err as Error).message), true);
    }
  }

  const created = (s: string) => new Date(s).toLocaleString(locale(), { dateStyle: 'medium', timeStyle: 'short' });
  const statusTone = (s: string) => (({ good: 'ok', caution: 'warn', warning: 'bad' }) as Record<string, 'ok' | 'warn' | 'bad'>)[s] ?? 'info';
  const kindOptions = $derived([
    { value: 'openai' as const, label: 'OpenAI' },
    { value: 'ollama' as const, label: t('Lokální model (Ollama)') },
  ]);
</script>

<PageHeader title={t('AI rozbor tréninku')}>
  {#snippet meta()}
    {t('Jednou týdně pošle jazykovému modelu souhrn posledních 6 týdnů (objem, zátěž, regenerace, pocit, plnění plánu, nejbližší závod) a ukáže rozbor, rizika a doporučení k plánu.')}
  {/snippet}
</PageHeader>

{#if error}
  <Notice tone="bad">{t('Stránku nejde načíst: {chyba}', { chyba: ts(error) })}</Notice>
{:else if !data}
  <Skeleton lines={6} />
{:else}
  <div class="grid">
    <div class="main">
      <Card title={t('Rozbor')} sub={shown ? t('{datum} · model {model}', { datum: created(shown.created_at), model: shown.model }) : ''}>
        {#snippet actions()}
          {#if data?.conf && data.can_write}
            <Button size="sm" variant="primary" icon="sparkles" {busy} onclick={runNow}>{t('Analyzovat teď')}</Button>
          {/if}
        {/snippet}
        {#if shown}
          <AiInsight insight={shown} />
          <div class="foot">
            <Button size="sm" variant="ghost" onclick={toggleSent}>{sent !== null ? t('Skrýt odeslaná data') : t('Co se poslalo do modelu')}</Button>
          </div>
          {#if sent !== null}<pre class="json">{sent}</pre>{/if}
        {:else}
          <Empty icon="sparkles" title={t('Zatím žádný rozbor')}>
            {data.conf ? t('Spusť první rozbor tlačítkem Analyzovat teď.') : t('Nejdřív nastav server modelu vpravo (nebo níž na mobilu).')}
          </Empty>
        {/if}
        {#if msg}<p class={['msg', msgBad ? 'bad' : 'muted']} aria-live="polite">{msg}</p>{/if}
      </Card>

      <Notice tone="info" icon="triangle-alert">
        {t('Rozbor píše jazykový model: může se mýlit a nejde o lékařskou radu. Nic se podle něj samo nemění; plán od trenérky má přednost. Při bolesti nebo nemoci se poraď s lékařem.')}
      </Notice>
    </div>

    <div class="side">
      <Card title={t('Server modelu')}>
        {#if data.conf && !editing}
          <dl class="kv">
            <dt>{t('Adresa')}</dt><dd class="mono">{data.conf.base}</dd>
            <dt>{t('Model')}</dt><dd class="mono">{data.conf.model}</dd>
            <dt>{t('Klíč')}</dt><dd>{data.conf.key_tail ? data.conf.key_tail : t('bez klíče')}</dd>
          </dl>
          {#if data.conf.external}
            <Badge tone="warn" icon="triangle-alert">{t('Souhrn odchází mimo domácí síť')}</Badge>
          {:else}
            <Badge tone="ok" icon="circle-check">{t('Data zůstávají v domácí síti')}</Badge>
          {/if}
          {#if data.can_write}
            <div class="row">
              <Button size="sm" onclick={edit}>{t('Změnit')}</Button>
              <Button size="sm" variant="ghost" onclick={remove}>{t('Vypnout')}</Button>
            </div>
          {/if}
        {:else if data.can_write && (editing || !data.other_conf)}
          {#if !editing}
            <p class="muted">{t('Bez nastaveného serveru se nic neposílá. Zvol OpenAI (vlastní klíč) nebo lokální model na NASu, kdy data neopustí domácí síť.')}</p>
          {/if}
          <form class="form" onsubmit={save}>
            <Segmented options={kindOptions} bind:value={kind} label={t('Druh serveru')} onchange={pick} />
            <Field label={t('Adresa API')} hint={kind === 'ollama' ? t('Ollama s OpenAI API, např. http://nas:11434/v1') : ''}>
              <input class="input mono" bind:value={base} autocomplete="off" spellcheck="false" disabled={busy} />
            </Field>
            <Field label={t('Model')} hint={kind === 'openai' ? t('Doporučený gpt-4.1-mini, rozbor stojí asi čtvrt centu. Levnější gpt-4o-mini v rozboru tréninku chybuje.') : t('Model musí být v Ollamě stažený (ollama pull).')}>
              <input class="input mono" bind:value={model} autocomplete="off" spellcheck="false" disabled={busy} />
            </Field>
            {#if savedKey}
              <div class="saved">
                <Badge tone="ok" icon="circle-check">{t('Klíč k OpenAI máš uložený ({tail})', { tail: data.openai_key_tail })}</Badge>
                <p class="muted">{t('Použije se stejný klíč jako u převodu plánu, nic dalšího nezadáváš.')}</p>
                <Button size="sm" variant="ghost" onclick={() => (otherKey = true)}>{t('Použít jiný klíč')}</Button>
              </div>
            {:else}
            <Field label={t('Klíč')} hint={kind === 'openai' && data.openai_key_tail ? t('Nový klíč nahradí uložený klíč k OpenAI i u převodu plánu.') : data.conf?.key_tail && base.trim().replace(/\/+$/, '') === data.conf.base ? t('Prázdné = ponechat uložený klíč.') : kind === 'openai' ? t('Klíč z platform.openai.com/api-keys; zpátky se ukazuje jen jeho konec.') : t('Lokální server klíč obvykle nechce.')}>
              <input class="input mono" type="password" bind:value={key} autocomplete="off" spellcheck="false" placeholder={kind === 'openai' ? 'sk-…' : ''} disabled={busy} />
            </Field>
            {/if}
            <div class="row">
              <Button type="submit" variant="primary" {busy} disabled={!base.trim() || !model.trim()}>{savedKey && !data.conf ? t('Zapnout AI rozbor') : t('Ověřit a uložit')}</Button>
              {#if editing}<Button variant="ghost" onclick={() => (editing = false)}>{t('Zrušit')}</Button>{/if}
            </div>
          </form>
        {:else if data.other_conf}
          <p class="muted">{t('Server modelu nastavil jiný uživatel, týdenní rozbor běží s ním.')}</p>
        {:else}
          <p class="muted">{t('Server modelu může nastavit jen uživatel s právem zápisu do tohoto modulu.')}</p>
        {/if}
      </Card>

      <Card title={t('Co se posílá')}>
        <p class="muted small">{t('Jen čísla za posledních 6 týdnů a text plánu na příští týden. Žádné jméno, poloha, názvy aktivit, poznámky ani název závodu.')}</p>
        <Button size="sm" variant="ghost" onclick={togglePreview}>{preview !== null ? t('Skrýt náhled') : t('Ukázat, co by se teď poslalo')}</Button>
        {#if preview !== null}<pre class="json">{preview}</pre>{/if}
      </Card>

      {#if data.history.length > 1}
        <Card title={t('Starší rozbory')} flush>
          <ul class="hist">
            {#each data.history as h (h.id)}
              <li>
                <button type="button" class={{ on: shown?.id === h.id }} onclick={() => open(h.id)}>
                  <span class="num">{dm(h.date)}</span>
                  <Badge tone={statusTone(h.status)} dot>{h.headline || '–'}</Badge>
                </button>
              </li>
            {/each}
          </ul>
        </Card>
      {/if}
    </div>
  </div>
{/if}

<style>
  .grid {
    display: grid;
    gap: var(--gap);
  }
  .main,
  .side {
    display: grid;
    gap: var(--gap);
    align-content: start;
    min-width: 0;
  }
  @media (min-width: 960px) {
    .grid {
      grid-template-columns: minmax(0, 2fr) minmax(0, 1fr);
    }
  }
  .foot {
    margin-top: var(--sp-3);
  }
  .json {
    max-height: 360px;
    overflow: auto;
    font-size: var(--fs-sm);
    background: var(--surface-3);
    border-radius: var(--r-md);
    padding: var(--sp-3);
    margin: var(--sp-2) 0 0;
  }
  .msg {
    margin: var(--sp-3) 0 0;
  }
  .bad {
    color: var(--bad);
  }
  .muted {
    color: var(--text-2);
  }
  .small {
    font-size: var(--fs-sm);
  }
  .mono {
    font-family: ui-monospace, monospace;
    word-break: break-all;
  }
  .kv {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 4px var(--sp-3);
    margin: 0 0 var(--sp-3);
  }
  .kv dt {
    color: var(--text-2);
  }
  .kv dd {
    margin: 0;
  }
  .saved {
    display: grid;
    gap: var(--sp-2);
    justify-items: start;
  }
  .row {
    display: flex;
    gap: var(--sp-2);
    flex-wrap: wrap;
    margin-top: var(--sp-3);
  }
  .form {
    display: grid;
    gap: var(--sp-3);
  }
  .hist {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .hist button {
    display: flex;
    gap: var(--sp-3);
    align-items: center;
    width: 100%;
    padding: var(--sp-2) var(--sp-4);
    background: none;
    border: 0;
    border-top: 1px solid var(--line);
    text-align: left;
    color: inherit;
    font: inherit;
    cursor: pointer;
  }
  .hist li:first-child button {
    border-top: 0;
  }
  .hist button:hover,
  .hist button.on {
    background: var(--accent-soft);
  }
  .hist .num {
    min-width: 3.5em;
    color: var(--text-2);
  }
</style>
