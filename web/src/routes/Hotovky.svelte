<script lang="ts" module>
  // návrh přes AI čeká mezi seznamem a editorem (/jidlo/hotovky/ai), po obnovení stránky se zahodí
  let pendingAi: unknown = null;
</script>

<script lang="ts">
  // Katalog hotových jídel (#349): svíčková, guláš, řízek… sestavené ze surovin ve vlastní databázi,
  // s variantami (počet knedlíků, příloha, velikost) a odhadem glykemické nálože. Hodnoty počítá Peaka
  // ze surovin; uživatel jen zkontroluje, které potraviny a kolik gramů.
  import { Badge, Button, Card, Empty, Field, Notice, PageHeader, Sheet, Skeleton, Toast } from '../lib/ui';
  import { t, ts } from '../lib/i18n.svelte';
  import { get, post, type Me } from '../lib/api';
  import { navigate, route } from '../lib/router.svelte';
  import { shrinkImage } from '../lib/image';
  import { untrack } from 'svelte';
  import { num } from '../lib/format';
  import Icon from '../components/Icon.svelte';

  let { me, params }: { me: Me; params: { id?: string } } = $props();

  type Nutr = { kcal: number | null; protein: number | null; carbs: number | null; fat: number | null };
  type Food = Nutr & { id: string; source: string; external_id: string; kind: string; name: string; brand: string; gl?: number | null };
  type Item = { id: string; name: string; variants: string[]; saved: string | null };
  // ai, prefer_ai: odhad hodnot suroviny od modelu a jeho předvýběr (#390)
  type Part = { label: string; query: string; en: string; candidates: Food[]; ai?: Food; prefer_ai?: boolean };
  type Draft = {
    template: string;
    name: string;
    parts: Part[];
    variants: { name: string; g: number[] }[];
    saved: string | null;
    // jen u návrhu přes AI (#350): otázky k ověření a shoda s katalogem
    questions?: string[];
    matched?: { template: string; name: string; variant: string; saved: string | null } | null;
  };
  type Hits = { own: Food[]; external: { module: string; name: string; items: Food[]; error: string | null }[] };

  let toast = $state<{ message: string; tone?: 'ok' | 'bad' } | null>(null);
  let error = $state('');
  let items = $state<Item[] | null>(null);
  let aiReady = $state(false);
  let draft = $state<Draft | null>(null);
  // editor: vybraná potravina ke každé surovině, názvy a gramy variant (řetězce kvůli desetinné čárce)
  let picks = $state<(Food | null)[]>([]);
  let variants = $state<{ name: string; g: string[] }[]>([]);
  let active = $state(0);
  let name = $state('');

  $effect(() => {
    const id = params.id;
    error = '';
    if (!id) {
      draft = null;
      get<{ items: Item[]; ai: boolean }>('/api/v1/jidlo/hotovky').then(
        (d) => ((items = d.items), (aiReady = d.ai)),
        (e) => (error = e.message),
      );
      return;
    }
    if (id === 'ai') {
      if (pendingAi) untrack(() => open(pendingAi as Draft));
      else navigate('/jidlo/hotovky', { replace: true });
      return;
    }
    get<Draft>('/api/v1/jidlo/hotovky/' + encodeURIComponent(id) + '/navrh').then(open, (e) => (error = e.message));
  });
  function open(d: Draft) {
    draft = d;
    name = d.name;
    picks = d.parts.map((p) => (p.prefer_ai && p.ai ? p.ai : (p.candidates[0] ?? p.ai ?? null)));
    variants = d.variants.map((v) => ({ name: v.name, g: v.g.map((x) => (x ? String(x).replace('.', ',') : '0')) }));
    // ?v=<varianta>: z fotky přiřazené ke katalogu
    const v = new URLSearchParams(route.search).get('v');
    active = Math.max(0, d.variants.findIndex((x) => x.name === v));
  }
  // rychlá oprava celé porce (odhad z fotky bývá mimo, #350)
  function scale(k: number) {
    const v = variants[active];
    v.g = v.g.map((s) => {
      const n = val(s);
      return n ? String(Math.round(n * k)).replace('.', ',') : s;
    });
  }

  // ---------- jídlo, které v katalogu není: návrh surovin přes AI ----------
  let aiText = $state('');
  let aiBusy = $state(false);
  // fotky jídla (#350): nejvýš 2, zmenšené v prohlížeči, neukládají se
  let photos = $state<string[]>([]);
  async function addPhoto(e: Event) {
    const f = (e.currentTarget as HTMLInputElement).files?.[0];
    (e.currentTarget as HTMLInputElement).value = '';
    if (!f) return;
    try {
      photos = [...photos, await shrinkImage(f)].slice(-2);
    } catch {
      toast = { message: t('Fotku nejde načíst, zkus jinou.'), tone: 'bad' };
    }
  }
  const matched = $derived(draft?.matched ?? null);
  const canAsk = $derived(photos.length > 0 || aiText.trim().length >= 3);
  async function askAi(ev: SubmitEvent) {
    ev.preventDefault();
    if (!canAsk) return;
    aiBusy = true;
    try {
      pendingAi = await post<Draft>('/api/v1/jidlo/hotovky/navrh-ai', { text: aiText.trim(), images: photos });
      photos = [];
      navigate('/jidlo/hotovky/ai');
    } catch (e) {
      toast = { message: (e as Error).message, tone: 'bad' };
    } finally {
      aiBusy = false;
    }
  }

  const val = (s: string) => {
    const n = Number(String(s).replace(',', '.'));
    return isFinite(n) && n > 0 ? n : 0;
  };
  const label = (f: Food) => (f.brand ? `${f.name} (${f.brand})` : f.name);
  // surovina s odhadem AI (#390) nemá id, dokud se neuloží
  const key = (f: Food) => f.id || `${f.source}:${f.external_id}`;
  const options = (p: Part) => (p.ai ? [...p.candidates, p.ai] : p.candidates);
  const anyAi = $derived(picks.some((f) => f?.source === 'ai'));
  // součty aktivní varianty; glykemická nálož jen když suroviny se známým odhadem pokrývají ≥ 70 % sacharidů
  const sum = $derived.by(() => {
    const v = variants[active];
    if (!v) return null;
    let g = 0,
      kcal = 0,
      protein = 0,
      carbs = 0,
      fat = 0,
      covered = 0,
      gl = 0,
      missing = 0;
    v.g.forEach((s, i) => {
      const w = val(s);
      if (!w) return;
      const f = picks[i];
      if (!f) return void missing++;
      const k = w / 100;
      g += w;
      kcal += (f.kcal ?? 0) * k;
      protein += (f.protein ?? 0) * k;
      const c = (f.carbs ?? 0) * k;
      carbs += c;
      fat += (f.fat ?? 0) * k;
      if (f.gl != null) {
        covered += c;
        gl += f.gl * k;
      }
    });
    const glEst = carbs <= g / 100 ? gl : covered / carbs >= 0.7 ? (gl * carbs) / covered : null;
    return { g, kcal, protein, carbs, fat, gl: glEst, missing };
  });
  const canSave = $derived(!!sum && sum.missing === 0 && sum.g > 0 && !!name.trim() && variants.every((v) => v.name.trim()));

  function addVariant() {
    const v = variants[active];
    variants.push({ name: t('Varianta {n}', { n: variants.length + 1 }), g: [...v.g] });
    active = variants.length - 1;
  }
  function removeVariant() {
    variants.splice(active, 1);
    active = Math.max(0, active - 1);
  }

  let saving = $state(false);
  async function save() {
    if (!draft || !canSave) return;
    saving = true;
    try {
      // nepoužitá surovina bez výběru se pošle jako null (server ji přeskočí)
      const body = {
        template: draft.template,
        name: name.trim(),
        parts: picks.map((f) => ({ food: f })),
        variants: variants.map((v) => ({ name: v.name.trim(), g: v.g.map(val) })),
      };
      const saved = await post<{ id: string }>('/api/v1/jidlo/hotovky', body);
      const fromAi = !draft.template;
      pendingAi = null;
      if (fromAi) {
        // jídlo z fotky nebo popisu: uloží se pro příště a rovnou se zapíše (#350)
        navigate('/jidlo?pridat=' + encodeURIComponent(saved.id) + '&varianta=' + encodeURIComponent(variants[active].name.trim()));
        return;
      }
      toast = { message: t('Jídlo uloženo, najdeš ho v jídelníčku při hledání.'), tone: 'ok' };
      navigate('/jidlo/hotovky');
    } catch (e) {
      toast = { message: (e as Error).message, tone: 'bad' };
    } finally {
      saving = false;
    }
  }

  // ---------- hledání jiné suroviny ----------
  let pickFor = $state(-1);
  let q = $state('');
  let hits = $state<Hits | null>(null);
  let searching = $state(false);
  let timer: ReturnType<typeof setTimeout> | undefined;
  function openSearch(i: number, query?: string) {
    pickFor = i;
    q = query ?? draft?.parts[i].query ?? '';
    hits = null;
    run();
  }
  function search() {
    clearTimeout(timer);
    timer = setTimeout(run, 350);
  }
  async function run() {
    const query = q.trim();
    if (!query) return void (hits = null);
    searching = true;
    try {
      const h = await get<Hits>('/api/v1/jidlo/hledat?q=' + encodeURIComponent(query));
      if (query === q.trim()) hits = { own: h.own.filter((f) => f.kind === 'food'), external: h.external };
    } catch (e) {
      toast = { message: (e as Error).message, tone: 'bad' };
    } finally {
      searching = false;
    }
  }
  function choose(f: Food) {
    picks[pickFor] = f;
    pickFor = -1;
  }
  const per = (f: Food) => `${num(f.kcal ?? 0)} kcal · ${t('sacharidy {g} g', { g: num(f.carbs ?? 0, 1) })} / 100 g`;
  const canWrite = $derived(me.can.food);
</script>

{#if !params.id}
  <PageHeader title={t('Hotová jídla')} subtitle={t('Typická česká jídla sestavená ze surovin ve tvé databázi, s variantami a odhadem glykemické nálože.')}>
    {#snippet actions()}<Button icon="arrow-left" onclick={() => navigate('/jidlo')}>{t('Jídelníček')}</Button>{/snippet}
  </PageHeader>
  {#if error}
    <Notice tone="bad">{error}</Notice>
  {:else if !items}
    <div aria-busy="true"><Skeleton height="320px" /></div>
  {:else}
    <Notice>{t('Hodnoty se počítají ze surovin v tvé databázi (nejlépe z naimportované NutriDatabáze). Glykemická nálož je odhad z tabulkových hodnot glykemického indexu.')}</Notice>
    {#if aiReady && canWrite}
      <Card class="ai">
        <form onsubmit={askAi}>
          <Field label={t('Jídlo, které tu není')} hint={t('Vyfoť ho nebo popiš. AI navrhne suroviny a gramy jedné porce, hodnoty pak spočítá Peaka ze tvé databáze.')} wide>
            <input class="input" bind:value={aiText} maxlength="300" placeholder={t('např. kuřecí nudlová polévka, velký talíř')} />
          </Field>
          <div class="photos">
            {#each photos as ph, i (i)}
              <button type="button" class="ph" onclick={() => (photos = photos.filter((_, j) => j !== i))} aria-label={t('Odebrat fotku')}>
                <img src={ph} alt="" /><span><Icon name="x" size={14} /></span>
              </button>
            {/each}
            {#if photos.length < 2}
              <label class="ph add">
                <input type="file" accept="image/*" capture="environment" onchange={addPhoto} />
                <Icon name="camera" size={22} /><small>{photos.length ? t('Další fotka') : t('Vyfotit jídlo')}</small>
              </label>
            {/if}
          </div>
          {#if photos.length}<p class="muted">{t('Fotky jdou jen na server modelu z AI rozboru a neukládají se. Odhad z fotky bývá mimo zhruba o třetinu, s poznámkou a kontrolou gramů je přesnější.')}</p>{/if}
          <div class="row"><Button type="submit" icon="sparkles" busy={aiBusy} disabled={!canAsk}>{t('Navrhnout suroviny')}</Button></div>
        </form>
      </Card>
    {/if}
    <ul class="catalog">
      {#each items as it (it.id)}
        <li>
          <button type="button" class="item" disabled={!canWrite} onclick={() => navigate('/jidlo/hotovky/' + it.id)}>
            <span class="en">
              {ts(it.name)}
              {#if it.saved}<Badge tone="ok">{t('uloženo')}</Badge>{/if}
              <small>{it.variants.join(' · ')}</small>
            </span>
            <Icon name={it.saved ? 'pencil' : 'plus'} size={18} />
          </button>
        </li>
      {/each}
    </ul>
  {/if}
{:else}
  <PageHeader title={draft ? (draft.template ? ts(draft.name) : draft.name) : t('Hotová jídla')} subtitle={t('Zkontroluj suroviny a gramy. Co v databázi chybí, najdi hledáním.')}>
    {#snippet actions()}<Button icon="arrow-left" onclick={() => navigate('/jidlo/hotovky')}>{t('Hotová jídla')}</Button>{/snippet}
  </PageHeader>
  {#if error}
    <Notice tone="bad">{error}</Notice>
  {:else if !draft}
    <div aria-busy="true"><Skeleton height="420px" /></div>
  {:else}
    {#if !draft.template}<Notice>{t('Složení navrhla AI, je to odhad. Zkontroluj suroviny i gramy.')}</Notice>{/if}
    {#if matched}
      <Card class="match">
        <p>{t('Vypadá to na jídlo z katalogu: {jidlo} ({varianta}).', { jidlo: ts(matched.name), varianta: matched.variant })}</p>
        <div class="row">
          {#if matched.saved}
            <Button variant="primary" icon="plus" onclick={() => navigate('/jidlo?pridat=' + encodeURIComponent(matched?.saved ?? '') + '&varianta=' + encodeURIComponent(matched?.variant ?? ''))}>{t('Zapsat z katalogu')}</Button>
          {:else}
            <Button icon="utensils" onclick={() => navigate('/jidlo/hotovky/' + matched?.template + '?v=' + encodeURIComponent(matched?.variant ?? ''))}>{t('Sestavit z katalogu')}</Button>
          {/if}
        </div>
      </Card>
    {/if}
    {#if draft.questions?.length}
      <Notice tone="warn">
        <b>{t('Co z fotky není poznat – uprav gramy podle skutečnosti:')}</b>
        <ul class="qs">{#each draft.questions as q (q)}<li>{q}</li>{/each}</ul>
      </Notice>
    {/if}
    {#if anyAi}
      <Notice>{t('Suroviny označené „odhad AI“ mají hodnoty odhadnuté modelem. Když najdeš potravinu v databázi nebo ze štítku, bude to přesnější.')}</Notice>
    {/if}
    {#if draft.saved}<Notice>{t('Jídlo už máš uložené, uložením ho přepíšeš (zápisy v jídelníčku zůstanou).')}</Notice>{/if}
    <Card>
      <Field label={t('Název jídla')} wide><input class="input" bind:value={name} maxlength="200" /></Field>
      <div class="chips" role="radiogroup" aria-label={t('Varianta')}>
        {#each variants as v, i (i)}
          <button type="button" role="radio" aria-checked={active === i} class={{ on: active === i }} onclick={() => (active = i)}>{v.name || '…'}</button>
        {/each}
        {#if variants.length < 8}<button type="button" onclick={addVariant}><Icon name="plus" size={16} /> {t('Varianta')}</button>{/if}
      </div>
      <div class="scale" role="group" aria-label={t('Velikost porce')}>
        <Button size="sm" variant="ghost" onclick={() => scale(0.75)}>{t('Menší porce')} −25 %</Button>
        <Button size="sm" variant="ghost" onclick={() => scale(1.25)}>{t('Větší porce')} +25 %</Button>
      </div>
      <div class="vrow">
        <Field label={t('Název varianty')}><input class="input" bind:value={variants[active].name} maxlength="60" /></Field>
        {#if variants.length > 1}<Button variant="ghost" icon="x" onclick={removeVariant}>{t('Odebrat variantu')}</Button>{/if}
      </div>
    </Card>

    <Card flush>
      <ul class="parts">
        {#each draft.parts as p, i (i)}
          <li class={{ off: !val(variants[active].g[i]) }}>
            <div class="pl">
              <b>{ts(p.label)}</b>
              {#if picks[i]}
                <button type="button" class="pick" onclick={() => openSearch(i)}
                  >{label(picks[i])}{#if picks[i].source === 'ai'}<Badge tone="accent">{t('odhad AI')}</Badge>{/if}<small>{per(picks[i])}</small></button
                >
              {:else}
                <button type="button" class={['pick', { miss: val(variants[active].g[i]) > 0 }]} onclick={() => openSearch(i)}>{t('Vybrat potravinu')}<small>{t('v databázi nic není, hledej')}</small></button>
              {/if}
              {#if options(p).length > 1}
                <select class="input alt" aria-label={t('Jiná nalezená potravina')} value={picks[i] ? key(picks[i]) : ''} onchange={(e) => (picks[i] = options(p).find((c) => key(c) === (e.currentTarget as HTMLSelectElement).value) ?? picks[i])}>
                  {#each options(p) as c (key(c))}<option value={key(c)}>{c.source === 'ai' ? t('Odhad AI: {n}', { n: label(c) }) : label(c)}</option>{/each}
                </select>
              {/if}
            </div>
            <label class="g">
              <input class="input" inputmode="decimal" bind:value={variants[active].g[i]} aria-label={t('Gramy – {surovina}', { surovina: ts(p.label) })} />
              <span>g</span>
            </label>
            {#if variants.some((v) => val(v.g[i]) > 0)}
              <Button size="sm" variant="ghost" icon="x" label={t('Vynechat ze všech variant')} onclick={() => variants.forEach((v) => (v.g[i] = '0'))} />
            {/if}
          </li>
        {/each}
      </ul>
    </Card>

    {#if sum}
      <Card class="tot">
        <dl>
          <div><dt>{t('Porce')}</dt><dd>{num(sum.g)} g</dd></div>
          <div><dt>kcal</dt><dd>{num(sum.kcal)}</dd></div>
          <div><dt>{t('Bílkoviny')}</dt><dd>{num(sum.protein)} g</dd></div>
          <div><dt>{t('Sacharidy')}</dt><dd>{num(sum.carbs)} g</dd></div>
          <div><dt>{t('Tuky')}</dt><dd>{num(sum.fat)} g</dd></div>
          <div><dt title={t('odhad z glykemického indexu surovin')}>{t('Glykemická nálož')}</dt><dd>{sum.gl == null ? '–' : '≈ ' + num(sum.gl)}</dd></div>
        </dl>
        {#if sum.missing}<p class="muted">{t('Vyber potravinu ke všem použitým surovinám, nebo jim dej 0 g.')}</p>{/if}
        {#if sum.gl == null && !sum.missing}<p class="muted">{t('Glykemickou nálož nejde odhadnout: hlavní zdroj sacharidů nemá tabulkový glykemický index.')}</p>{/if}
        <div class="row"><Button variant="primary" icon="check" busy={saving} disabled={!canSave} onclick={save}>{t('Uložit jídlo')}</Button></div>
      </Card>
    {/if}
  {/if}
{/if}

<Sheet open={pickFor >= 0} title={draft && pickFor >= 0 ? ts(draft.parts[pickFor].label) : ''} onclose={() => (pickFor = -1)}>
  <div class="sbar">
    <Icon name="search" size={18} />
    <input class="input" type="search" enterkeyhint="search" autocomplete="off" bind:value={q} oninput={search} aria-label={t('Hledat potravinu')} />
  </div>
  {#if draft && pickFor >= 0 && draft.parts[pickFor].ai}
    <ul class="hits">
      <li>
        <button type="button" onclick={() => choose(draft!.parts[pickFor].ai!)}
          ><span class="en">{t('Odhad AI: {n}', { n: ts(draft.parts[pickFor].label) })}<small>{per(draft.parts[pickFor].ai!)}</small></span><Icon name="sparkles" size={18} /></button
        >
      </li>
    </ul>
  {/if}
  {#if draft && pickFor >= 0}
    <p class="muted">
      {t('Databáze USDA hledá anglicky:')}
      <button type="button" class="link" onclick={() => openSearch(pickFor, draft?.parts[pickFor].en)}>{draft.parts[pickFor].en}</button>
    </p>
  {/if}
  {#if searching && !hits}<Skeleton height="120px" />{/if}
  {#if hits}
    {#if hits.own.length}<h4>{t('Vlastní databáze')}</h4>{/if}
    <ul class="hits">
      {#each hits.own as f (f.id)}
        <li><button type="button" onclick={() => choose(f)}><span class="en">{label(f)}<small>{per(f)}</small></span><Icon name="plus" size={18} /></button></li>
      {/each}
    </ul>
    {#each hits.external as x (x.module)}
      {#if x.items.length || x.error}
        <h4>{ts(x.name)}</h4>
        {#if x.error}<p class="muted">{ts(x.error)}</p>{/if}
        <ul class="hits">
          {#each x.items as f (f.source + f.external_id + f.name)}
            <li><button type="button" onclick={() => choose(f)}><span class="en">{label(f)}<small>{per(f)}</small></span><Icon name="plus" size={18} /></button></li>
          {/each}
        </ul>
      {/if}
    {/each}
    {#if !searching && !hits.own.length && !hits.external.some((x) => x.items.length)}
      <Empty compact icon="search" title={t('Nic nenalezeno')}>{t('Zkus jiný název, nebo potravinu založ v jídelníčku.')}</Empty>
    {/if}
  {/if}
</Sheet>

{#if toast}<Toast message={toast.message} tone={toast.tone ?? 'info'} ondismiss={() => (toast = null)} />{/if}

<style>
  .catalog,
  .parts,
  .hits {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  :global(.ai) {
    margin-top: var(--sp-3);
  }
  :global(.match) p {
    margin: 0;
  }
  .qs {
    margin: var(--sp-1) 0 0;
    padding-left: 1.2em;
  }
  .scale {
    display: flex;
    flex-wrap: wrap;
    gap: var(--sp-2);
    margin-bottom: var(--sp-2);
  }
  .photos {
    display: flex;
    gap: var(--sp-2);
    margin: var(--sp-3) 0;
  }
  .ph {
    position: relative;
    display: grid;
    place-items: center;
    align-content: center;
    gap: var(--sp-1);
    width: 88px;
    height: 88px;
    padding: 0;
    border: 1px dashed var(--line);
    border-radius: var(--r-md);
    background: var(--surface);
    color: var(--muted);
    overflow: hidden;
    cursor: pointer;
  }
  .ph img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .ph span {
    position: absolute;
    top: 4px;
    right: 4px;
    display: grid;
    place-items: center;
    width: 22px;
    height: 22px;
    border-radius: var(--r-full);
    background: var(--surface);
    color: var(--text, inherit);
  }
  .ph input {
    position: absolute;
    inset: 0;
    opacity: 0;
    cursor: pointer;
  }
  .catalog {
    display: grid;
    gap: var(--sp-2);
    margin-top: var(--sp-4);
  }
  .item,
  .hits button {
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    width: 100%;
    min-height: 56px;
    padding: var(--sp-3) var(--sp-4);
    border: 1px solid var(--line);
    border-radius: var(--r-md);
    background: var(--surface);
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: pointer;
  }
  .hits button {
    border: 0;
    border-radius: 0;
    padding: var(--sp-2) 0;
  }
  .hits li + li {
    border-top: 1px solid var(--line);
  }
  .en {
    flex: 1;
    min-width: 0;
  }
  .en small,
  .pick small {
    display: block;
    color: var(--muted);
    font-size: var(--fs-sm);
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: var(--sp-2);
    margin: var(--sp-3) 0;
  }
  .chips button {
    display: inline-flex;
    align-items: center;
    gap: var(--sp-1);
    min-height: 40px;
    padding: 0 var(--sp-3);
    border-radius: var(--r-full);
    border: 1px solid var(--line);
    background: var(--surface);
    color: inherit;
    font: inherit;
    cursor: pointer;
  }
  .chips button.on {
    border-color: var(--accent);
    background: var(--accent-soft);
  }
  .vrow {
    display: flex;
    align-items: flex-end;
    gap: var(--sp-3);
    flex-wrap: wrap;
  }
  .parts li {
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    padding: var(--sp-3) var(--sp-4);
  }
  .parts li + li {
    border-top: 1px solid var(--line);
  }
  .parts li.off .pl {
    opacity: 0.55;
  }
  .pl {
    flex: 1;
    min-width: 0;
    display: grid;
    gap: var(--sp-1);
  }
  .pick {
    padding: 0;
    border: 0;
    background: none;
    color: var(--accent);
    font: inherit;
    text-align: left;
    cursor: pointer;
  }
  .pick :global(.badge) {
    margin-left: var(--sp-2);
    vertical-align: middle;
  }
  .pick.miss {
    color: var(--bad);
  }
  .alt {
    max-width: 100%;
    font-size: var(--fs-sm);
  }
  .g {
    display: flex;
    align-items: center;
    gap: var(--sp-1);
  }
  .g input {
    width: 5.5em;
    text-align: right;
  }
  :global(.tot) dl {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(110px, 1fr));
    gap: var(--sp-3);
    margin: 0;
  }
  :global(.tot) dd {
    margin: 0;
    font-size: var(--fs-lg);
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }
  :global(.tot) dt {
    color: var(--muted);
    font-size: var(--fs-sm);
  }
  .row {
    display: flex;
    justify-content: flex-end;
    margin-top: var(--sp-3);
  }
  .sbar {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
  }
  .link {
    padding: 0;
    border: 0;
    background: none;
    color: var(--accent);
    font: inherit;
    text-decoration: underline;
    cursor: pointer;
  }
  .muted {
    color: var(--muted);
  }
  h4 {
    margin: var(--sp-4) 0 var(--sp-1);
    font-size: var(--fs-sm);
    color: var(--muted);
  }
</style>
