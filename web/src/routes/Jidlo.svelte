<script lang="ts">
  // Jídelníček (#345): zápis jídla na telefonu na pár klepnutí a denní přehled proti výdeji (#342).
  // Hledání ve vlastní databázi i v modulech databází (#344), naposledy zapsané, porce, uložená jídla,
  // kopie jídla ze včerejška.
  import { Button, Card, Empty, Field, Notice, PageHeader, Sheet, Skeleton, Toast } from '../lib/ui';
  import { locale, t, ts } from '../lib/i18n.svelte';
  import { get, post, put, del, type Me } from '../lib/api';
  import { navigate, route } from '../lib/router.svelte';
  import { num } from '../lib/format';
  import Icon from '../components/Icon.svelte';
  import BarcodeScanner from '../components/BarcodeScanner.svelte';
  import PageLinks from '../components/PageLinks.svelte';
  import LabelReader, { type LabelResult } from '../components/LabelReader.svelte';

  let { me }: { me: Me } = $props();

  type Nutr = { kcal: number | null; protein: number | null; carbs: number | null; sugar: number | null; fat: number | null; sat_fat: number | null; fiber: number | null; salt: number | null };
  type Portion = { name: string; g: number };
  type Variant = { name: string; g: number; per100: Nutr; gl: number | null };
  type Food = Nutr & {
    id: string;
    source: string;
    external_id: string;
    kind: 'food' | 'recipe';
    name: string;
    brand: string;
    barcode: string;
    package_g: number | null;
    portions: Portion[];
    ingredients: { food_id: string; g: number; name: string }[];
    variants?: Variant[];
    gl?: number | null;
    uses: number;
  };
  type Entry = Nutr & { id: string; date: string; time: string; meal: string; food_id: string; name: string; grams: number; portion: string; note: string; gl: number | null };
  type Meal = Nutr & { meal: string; label: string; entries: Entry[]; gl: number | null };
  type Day = { date: string; meals: Meal[]; total: Nutr; gl: number | null };
  type Hits = { own: Food[]; external: { module: string; name: string; items: Food[]; error: string | null }[] };
  type Energy = { days: { date: string; total: number | null }[]; forecast: { date: string; total: number | null }[]; today?: { date: string; total: number | null } };

  const iso = (d: Date) => `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
  const shift = (s: string, n: number) => {
    const d = new Date(s + 'T12:00:00');
    d.setDate(d.getDate() + n);
    return iso(d);
  };
  const today = iso(new Date());
  const date = $derived(new URLSearchParams(route.search).get('den') ?? today);
  const go = (d: string) => navigate('/jidlo' + (d === today ? '' : '?den=' + d), { replace: true, scroll: false });
  const title = (d: string) =>
    d === today ? t('Dnes') : d === shift(today, -1) ? t('Včera') : d === shift(today, 1) ? t('Zítra') : new Date(d + 'T12:00:00').toLocaleDateString(locale(), { weekday: 'long', day: 'numeric', month: 'long' });

  let day = $state<Day | null>(null);
  let error = $state('');
  let toast = $state<{ message: string; tone?: 'ok' | 'bad' } | null>(null);
  async function load() {
    try {
      day = await get<Day>('/api/v1/jidlo/den/' + date);
      error = '';
    } catch (e) {
      error = (e as Error).message;
    }
  }
  $effect(() => {
    void date;
    load();
  });

  // výdej z modulu Energie, když je zapnutý a smí se číst (jádro o modulu neví, web se jen zeptá)
  let energy = $state<Energy | null>(null);
  get<Energy>('/m/energy/data?days=60').then(
    (d) => (energy = d),
    () => {},
  );
  const burn = $derived.by(() => {
    if (!energy) return null;
    const f = energy.forecast.find((x) => x.date === date);
    const p = energy.days.find((x) => x.date === date);
    // dnešek: celý den podle plánu a běžného dne, nebo skutečnost, pokud už je vyšší
    if (date === today && energy.today?.total != null) return { kcal: Math.max(energy.today.total, p?.total ?? 0), forecast: true };
    if (date > today && f?.total != null) return { kcal: f.total, forecast: true };
    if (p?.total != null) return { kcal: p.total, forecast: false };
    return null;
  });

  const kcal = (v: number | null | undefined) => num(v ?? 0);
  const g = (v: number | null | undefined) => num(v ?? 0, (v ?? 0) < 10 ? 1 : 0);
  // podíl makroživin na energii
  const split = (n: Nutr) => {
    const p = (n.protein ?? 0) * 4,
      c = (n.carbs ?? 0) * 4,
      f = (n.fat ?? 0) * 9;
    const s = p + c + f || 1;
    return { p: (p / s) * 100, c: (c / s) * 100, f: (f / s) * 100 };
  };

  // ---------- přidání ----------
  let sheet = $state<'' | 'add' | 'amount' | 'new' | 'edit' | 'scan' | 'label'>('');
  let meal = $state('breakfast');
  let q = $state('');
  let hits = $state<Hits | null>(null);
  let searching = $state(false);
  let timer: ReturnType<typeof setTimeout> | undefined;
  let seq = 0;
  function search() {
    clearTimeout(timer);
    timer = setTimeout(async () => {
      const n = ++seq;
      searching = true;
      try {
        const r = await get<Hits>('/api/v1/jidlo/hledat?q=' + encodeURIComponent(q.trim()));
        if (n === seq) hits = r;
      } catch (e) {
        if (n === seq) toast = { message: (e as Error).message, tone: 'bad' };
      } finally {
        if (n === seq) searching = false;
      }
    }, q.trim() ? 300 : 0);
  }
  function openAdd(m: string) {
    meal = m;
    q = '';
    hits = null;
    sheet = 'add';
    search();
  }
  // čárový kód: vlastní databáze, jinak moduly (nalezený se uloží); nenalezený → nová potravina s kódem
  let looking = $state(false);
  async function byCode(code: string) {
    looking = true;
    try {
      const f = await get<Food>('/api/v1/jidlo/kod/' + encodeURIComponent(code));
      await pick(f);
    } catch (e) {
      if ((e as { status?: number }).status === 404) {
        q = code;
        openNew();
        toast = { message: t('Výrobek s kódem {kod} se nenašel, zapiš ho podle štítku', { kod: code }) };
      } else toast = { message: (e as Error).message, tone: 'bad' };
    } finally {
      looking = false;
    }
  }
  function searchKey(e: KeyboardEvent) {
    if (e.key === 'Enter' && /^\d{8,14}$/.test(q.trim())) {
      e.preventDefault();
      byCode(q.trim());
    }
  }

  // výchozí jídlo podle denní doby
  const mealNow = () => {
    const h = new Date().getHours();
    return h < 10 ? 'breakfast' : h < 15 ? 'lunch' : h >= 17 && h < 22 ? 'dinner' : 'snack';
  };

  // ---------- množství ----------
  let food = $state<Food | null>(null);
  let portion = $state('');
  let amount = $state('');
  // varianta jídla z katalogu hotovek (#349): 6 knedlíků místo 4 apod.
  let variant = $state('');
  let editing = $state<Entry | null>(null);
  const chosen = $derived(food?.variants?.find((v) => v.name === variant) ?? null);
  const grams = $derived.by(() => {
    const a = Number(String(amount).replace(',', '.'));
    if (!food || !isFinite(a) || a <= 0) return 0;
    if (chosen) return chosen.g * a;
    const p = food.portions.find((x) => x.name === portion);
    return p ? p.g * a : a;
  });
  const preview = $derived.by(() => {
    if (!food) return null;
    const k = grams / 100;
    const n: Nutr = chosen ? chosen.per100 : food;
    const gl = chosen ? chosen.gl : food.gl;
    return { kcal: (n.kcal ?? 0) * k, protein: (n.protein ?? 0) * k, carbs: (n.carbs ?? 0) * k, fat: (n.fat ?? 0) * k, gl: gl == null ? null : gl * k };
  });
  function pickVariant(name: string) {
    variant = name;
    portion = '';
    amount = '1';
  }
  async function pick(f: Food) {
    if (!f.id) {
      // výsledek z externí databáze se uloží do vlastní, až když se použije
      try {
        f = (await post<{ food: Food }>('/api/v1/jidlo/potraviny', f)).food;
      } catch (e) {
        toast = { message: (e as Error).message, tone: 'bad' };
        return;
      }
    }
    food = f;
    editing = null;
    const first = f.portions[0];
    portion = first ? first.name : '';
    amount = first ? '1' : '100';
    variant = f.variants?.[0]?.name ?? '';
    if (variant) portion = '';
    sheet = 'amount';
  }
  async function editEntry(e: Entry) {
    try {
      food = (await get<{ food: Food }>('/api/v1/jidlo/potraviny/' + encodeURIComponent(e.food_id))).food;
    } catch {
      food = null;
    }
    editing = e;
    meal = e.meal;
    portion = '';
    amount = String(e.grams).replace('.', ',');
    variant = '';
    // zápis varianty: „6 knedlíků“ nebo „2 × 6 knedlíků“
    const m = /^(?:([\d,]+) × )?(.+)$/.exec(e.portion);
    const v = m && food?.variants?.find((x) => x.name === m[2]);
    if (v) {
      variant = v.name;
      amount = m[1] ?? '1';
    }
    sheet = food ? 'amount' : 'edit';
  }
  // ?pridat=<id>&varianta=…: jídlo právě uložené z fotky nebo katalogu (#350) se rovnou otevře k zápisu
  $effect(() => {
    const sp = new URLSearchParams(route.search);
    const id = sp.get('pridat');
    if (!id || !day) return;
    const v = sp.get('varianta') ?? '';
    sp.delete('pridat');
    sp.delete('varianta');
    navigate('/jidlo' + (sp.size ? '?' + sp : ''), { replace: true, scroll: false });
    get<{ food: Food }>('/api/v1/jidlo/potraviny/' + encodeURIComponent(id)).then(
      async (r) => {
        meal = date === today ? mealNow() : 'snack';
        await pick(r.food);
        if (r.food.variants?.some((x) => x.name === v)) pickVariant(v);
      },
      (e) => (toast = { message: (e as Error).message, tone: 'bad' }),
    );
  });
  let saving = $state(false);
  async function saveEntry(ev: SubmitEvent) {
    ev.preventDefault();
    if (!food || grams <= 0) return;
    saving = true;
    const count = Number(String(amount).replace(',', '.'));
    const body = chosen
      ? { date: editing?.date ?? date, time: editing?.time ?? '', meal, food_id: food.id, variant: chosen.name, count }
      : { date: editing?.date ?? date, time: editing?.time ?? '', meal, food_id: food.id, grams: portion ? undefined : grams, portion, count: portion ? count : undefined };
    try {
      if (editing) await put('/api/v1/jidlo/zapisy/' + encodeURIComponent(editing.id), body);
      else await post('/api/v1/jidlo/zapisy', body);
      sheet = '';
      await load();
    } catch (e) {
      toast = { message: (e as Error).message, tone: 'bad' };
    } finally {
      saving = false;
    }
  }
  async function removeEntry(e: Entry) {
    try {
      await del('/api/v1/jidlo/zapisy/' + encodeURIComponent(e.id));
      sheet = '';
      await load();
      toast = { message: t('Smazáno: {nazev}', { nazev: e.name }), tone: 'ok' };
    } catch (err) {
      toast = { message: (err as Error).message, tone: 'bad' };
    }
  }

  // ---------- včerejší jídlo, uložené jídlo ----------
  async function copyYesterday(m: string) {
    try {
      const r = await post<{ copied: number }>(`/api/v1/jidlo/den/${date}/kopirovat`, { from: shift(date, -1), meal: m });
      await load();
      toast = r.copied ? { message: t('Zkopírováno ze včerejška'), tone: 'ok' } : { message: t('Včera tu nic zapsané není') };
    } catch (e) {
      toast = { message: (e as Error).message, tone: 'bad' };
    }
  }
  async function saveMeal(m: Meal) {
    const name = prompt(t('Název jídla'), m.entries.map((e) => e.name.split(' (')[0]).join(', ').slice(0, 80));
    if (!name) return;
    const total = m.entries.reduce((s, e) => s + e.grams, 0);
    try {
      await post('/api/v1/jidlo/potraviny', {
        kind: 'recipe',
        name,
        package_g: total,
        portions: [{ name: t('celé jídlo'), g: total }],
        ingredients: m.entries.map((e) => ({ food_id: e.food_id, g: e.grams })),
      });
      toast = { message: t('Jídlo uloženo, najdeš ho v hledání'), tone: 'ok' };
    } catch (e) {
      toast = { message: (e as Error).message, tone: 'bad' };
    }
  }

  // ---------- nová potravina ----------
  const FIELDS: [keyof Nutr, string, string][] = $derived([
    ['kcal', t('Energie'), 'kcal'],
    ['protein', t('Bílkoviny'), 'g'],
    ['carbs', t('Sacharidy'), 'g'],
    ['sugar', t('z toho cukry'), 'g'],
    ['fat', t('Tuky'), 'g'],
    ['sat_fat', t('z toho nasycené'), 'g'],
    ['fiber', t('Vláknina'), 'g'],
    ['salt', t('Sůl'), 'g'],
  ]);
  const NKEYS: (keyof Nutr)[] = ['kcal', 'protein', 'carbs', 'sugar', 'fat', 'sat_fat', 'fiber', 'salt'];
  const blank = () => ({ name: '', brand: '', barcode: '', package_g: '', portion_name: '', portion_g: '', ...Object.fromEntries(NKEYS.map((k) => [k, ''])) }) as Record<string, string>;
  let nf = $state(blank());
  let nfError = $state('');
  // štítek přes AI (#347): rozpory k ruční kontrole a pole, kterých se týkají
  let nfWarn = $state<{ message: string; fields: string[] }[]>([]);
  let fromLabel = $state(false);
  const warnField = (k: string) => nfWarn.some((w) => w.fields.includes(k));
  let labelAvailable = $state(false);
  get<{ available: boolean }>('/api/v1/jidlo/stitek').then(
    (r) => (labelAvailable = r.available),
    () => {},
  );
  function openNew() {
    nf = { ...blank(), name: q.trim() && !/^\d+$/.test(q.trim()) ? q.trim() : '', barcode: /^\d{8,14}$/.test(q.trim()) ? q.trim() : '' };
    nfError = '';
    nfWarn = [];
    fromLabel = false;
    sheet = 'new';
  }
  function openLabel() {
    if (sheet !== 'new') openNew();
    sheet = 'label';
  }
  function labelRead(r: LabelResult) {
    const f = r.food;
    const s = (v: unknown) => (v == null ? '' : String(v).replace('.', ','));
    nf = {
      ...nf,
      name: f.name || nf.name,
      brand: f.brand || nf.brand,
      barcode: nf.barcode || f.barcode,
      package_g: s(f.package_g),
      portion_name: f.portions[0]?.name ?? nf.portion_name,
      portion_g: s(f.portions[0]?.g ?? nf.portion_g),
      ...Object.fromEntries(NKEYS.map((k) => [k, s(f[k])])),
    };
    nfWarn = r.warnings;
    fromLabel = true;
    sheet = 'new';
  }
  const numOrNull = (s: string) => (String(s).trim() === '' ? null : Number(String(s).replace(',', '.')));
  async function createFood(ev: SubmitEvent) {
    ev.preventDefault();
    nfError = '';
    const body: Record<string, unknown> = { source: fromLabel ? 'label' : '', name: nf.name, brand: nf.brand, barcode: nf.barcode, package_g: numOrNull(nf.package_g), portions: nf.portion_name && nf.portion_g ? [{ name: nf.portion_name, g: numOrNull(nf.portion_g) }] : [] };
    for (const k of NKEYS) body[k] = numOrNull(nf[k]);
    try {
      const r = await post<{ food: Food; warnings: string[] }>('/api/v1/jidlo/potraviny', body);
      if (r.warnings.length) toast = { message: t('Zkontroluj hodnoty: {co}', { co: r.warnings.map((w) => ts(w)).join(', ') }) };
      await pick(r.food);
    } catch (e) {
      nfError = (e as Error).message;
    }
  }

  const label = (f: Food) => (f.brand ? `${f.name} · ${f.brand}` : f.name);
  const per = (f: Food) => (f.portions[0] && f.kind === 'recipe' ? t('{kcal} kcal / {porce}', { kcal: kcal(((f.kcal ?? 0) * f.portions[0].g) / 100), porce: f.portions[0].name }) : t('{kcal} kcal / 100 g', { kcal: kcal(f.kcal) }));
  const amountLabel = (e: Entry) => (e.portion ? `${e.portion} · ${num(e.grams)} g` : `${num(e.grams)} g`);
  const canWrite = $derived(me.can.food);
  const s = $derived(split(day?.total ?? ({} as Nutr)));
</script>

<PageHeader title={t('Jídelníček')} subtitle={t('Co jíš, proti tomu, kolik vydáš. Hodnoty z vlastní databáze potravin a štítků.')}>
  {#snippet actions()}
    <Button icon="utensils" onclick={() => navigate('/jidlo/hotovky')}>{t('Hotová jídla')}</Button>
    <PageLinks parent="/app/jidlo" />
  {/snippet}
</PageHeader>

<nav class="days" aria-label={t('Den')}>
  <Button variant="ghost" icon="chevron-left" label={t('Předchozí den')} onclick={() => go(shift(date, -1))} />
  <input class="input" type="date" value={date} onchange={(e) => go((e.currentTarget as HTMLInputElement).value || today)} aria-label={t('Den')} />
  <h2>{title(date)}</h2>
  <Button variant="ghost" icon="chevron-right" label={t('Další den')} onclick={() => go(shift(date, 1))} />
</nav>

{#if error}
  <Notice tone="bad">{t('Jídelníček nejde načíst: {chyba}', { chyba: error })}</Notice>
{:else if !day}
  <div aria-busy="true"><Skeleton height="320px" /></div>
{:else}
  <Card class="sum">
    <div class="big">
      <div>
        <span class="lbl">{t('Snědeno')}</span>
        <b>{kcal(day.total.kcal)}</b> <span class="unit">kcal</span>
      </div>
      {#if burn}
        <div>
          <span class="lbl">{t('Výdej')}</span>
          <b title={burn.forecast ? t('odhad celého dne podle plánu a běžného dne') : undefined}>{burn.forecast ? '≈ ' : ''}{kcal(burn.kcal)}</b> <span class="unit">kcal</span>
        </div>
        <div>
          {#if (day.total.kcal ?? 0) <= burn.kcal}
            <span class="lbl">{t('Zbývá')}</span>
            <b>{kcal(burn.kcal - (day.total.kcal ?? 0))}</b>
          {:else}
            <span class="lbl">{t('Nad výdej')}</span>
            <b class="over">{kcal((day.total.kcal ?? 0) - burn.kcal)}</b>
          {/if}
          <span class="unit">kcal</span>
        </div>
      {/if}
    </div>
    {#if burn}
      <div class="meter" role="img" aria-label={t('Snědeno {a} z {b} kcal', { a: kcal(day.total.kcal), b: kcal(burn.kcal) })}>
        <span style:width={Math.min(100, ((day.total.kcal ?? 0) / Math.max(1, burn.kcal)) * 100) + '%'}></span>
      </div>
    {/if}
    <dl class="macros">
      <div><dt><i class="dot p"></i>{t('Bílkoviny')}</dt><dd>{g(day.total.protein)} g <small>{num(s.p)} %</small></dd></div>
      <div><dt><i class="dot c"></i>{t('Sacharidy')}</dt><dd>{g(day.total.carbs)} g <small>{num(s.c)} %</small></dd></div>
      <div><dt><i class="dot f"></i>{t('Tuky')}</dt><dd>{g(day.total.fat)} g <small>{num(s.f)} %</small></dd></div>
      <div><dt>{t('Vláknina')}</dt><dd>{g(day.total.fiber)} g</dd></div>
      {#if day.gl != null}
        <div><dt title={t('odhad z glykemického indexu surovin, jen u zápisů se známým odhadem')}>{t('Glykemická nálož')}</dt><dd>≈ {num(day.gl)}</dd></div>
      {/if}
    </dl>
    {#if (day.total.kcal ?? 0) > 0}
      <div class="bar" aria-hidden="true"><span class="p" style:flex={s.p}></span><span class="c" style:flex={s.c}></span><span class="f" style:flex={s.f}></span></div>
    {/if}
  </Card>

  <div class="meals">
    {#each day.meals as m (m.meal)}
      <Card flush>
        <header class="mh">
          <h3>{ts(m.label)}</h3>
          <span class="mk">{m.entries.length ? kcal(m.kcal) + ' kcal' : ''}</span>
          {#if canWrite}
            <Button size="sm" icon="plus" onclick={() => openAdd(m.meal)}>{t('Přidat')}</Button>
          {/if}
        </header>
        {#if m.entries.length}
          <ul class="entries">
            {#each m.entries as e (e.id)}
              <li>
                <button type="button" class="entry" disabled={!canWrite} onclick={() => editEntry(e)}>
                  <span class="en">{e.name}<small>{amountLabel(e)}</small></span>
                  <span class="ek">{kcal(e.kcal)}</span>
                </button>
              </li>
            {/each}
          </ul>
          {#if canWrite && m.entries.length > 1}
            <div class="mf"><Button size="sm" variant="ghost" icon="copy" onclick={() => saveMeal(m)}>{t('Uložit jako jídlo')}</Button></div>
          {/if}
        {:else if canWrite}
          <div class="mf"><Button size="sm" variant="ghost" icon="refresh-cw" onclick={() => copyYesterday(m.meal)}>{t('Jako včera')}</Button></div>
        {/if}
      </Card>
    {/each}
  </div>

  {#if canWrite}
    <button type="button" class="fab" onclick={() => openAdd(date === today ? mealNow() : 'snack')} aria-label={t('Zapsat jídlo')}><Icon name="plus" size={26} /></button>
  {/if}
{/if}

<Sheet open={sheet === 'add'} title={t('Přidat – {jidlo}', { jidlo: ts(day?.meals.find((m) => m.meal === meal)?.label ?? '') })} onclose={() => sheet === 'add' && (sheet = '')}>
  <div class="search">
    <Icon name="search" size={18} />
    <!-- svelte-ignore a11y_autofocus -->
    <input class="input" type="search" enterkeyhint="search" autocomplete="off" autofocus placeholder={t('Název, značka nebo čárový kód')} bind:value={q} oninput={search} onkeydown={searchKey} />
    <Button icon="scan-barcode" label={t('Načíst čárový kód')} onclick={() => (sheet = 'scan')} />
  </div>
  {#if hits}
    {#if !q.trim() && hits.own.length}<h4>{t('Naposledy')}</h4>{/if}
    <ul class="hits">
      {#each hits.own as f (f.id)}
        <li>
          <button type="button" onclick={() => pick(f)}>
            <span class="en">{label(f)}{#if f.kind === 'recipe'}<em>{t('jídlo')}</em>{/if}<small>{per(f)}</small></span>
            <Icon name="plus" size={18} />
          </button>
        </li>
      {/each}
    </ul>
    {#each hits.external as x (x.module)}
      {#if x.items.length || x.error}
        <h4>{ts(x.name)}</h4>
        {#if x.error}<p class="muted">{ts(x.error)}</p>{/if}
        <ul class="hits">
          {#each x.items as f (f.source + f.external_id + f.name)}
            <li>
              <button type="button" onclick={() => pick(f)}>
                <span class="en">{label(f)}<small>{per(f)}</small></span>
                <Icon name="plus" size={18} />
              </button>
            </li>
          {/each}
        </ul>
      {/if}
    {/each}
    {#if q.trim() && !searching && !hits.own.length && !hits.external.some((x) => x.items.length)}
      <Empty compact icon="search" title={t('Nic nenalezeno')}>{t('Zapiš potravinu podle štítku, příště už ji najdeš.')}</Empty>
    {:else if !q.trim() && !hits.own.length}
      <p class="muted">{t('Začni psát název. Co jednou zapíšeš, najdeš příště hned tady.')}</p>
    {/if}
  {/if}
  <div class="new">
    <Button icon="plus" onclick={openNew}>{t('Nová potravina')}</Button>
    {#if labelAvailable}<Button icon="camera" onclick={openLabel}>{t('Vyfotit štítek')}</Button>{/if}
    {#if labelAvailable}<Button icon="sparkles" onclick={() => navigate('/jidlo/hotovky')}>{t('Vyfotit jídlo')}</Button>{/if}
  </div>
</Sheet>

<Sheet open={sheet === 'amount'} title={food ? label(food) : ''} onclose={() => sheet === 'amount' && (sheet = '')}>
  {#if food}
    <form onsubmit={saveEntry} class="amount">
      {#if food.variants?.length}
        <div class="chips" role="radiogroup" aria-label={t('Varianta')}>
          {#each food.variants as v (v.name)}
            <button type="button" role="radio" aria-checked={variant === v.name} class={{ on: variant === v.name }} onclick={() => pickVariant(v.name)}>{v.name} <small>{num(v.g)} g</small></button>
          {/each}
          <button type="button" role="radio" aria-checked={variant === ''} class={{ on: variant === '' }} onclick={() => ((variant = ''), (amount = String(Math.round(grams) || 100)))}>{t('gramy')}</button>
        </div>
      {:else if food.portions.length}
        <div class="chips" role="radiogroup" aria-label={t('Jednotka')}>
          {#each food.portions as p (p.name)}
            <button type="button" role="radio" aria-checked={portion === p.name} class={{ on: portion === p.name }} onclick={() => ((portion = p.name), (amount = '1'))}>{p.name} <small>{num(p.g)} g</small></button>
          {/each}
          <button type="button" role="radio" aria-checked={portion === ''} class={{ on: portion === '' }} onclick={() => ((portion = ''), (amount = String(Math.round(grams) || 100)))}>{t('gramy')}</button>
        </div>
      {/if}
      <Field label={portion || chosen ? t('Počet porcí') : t('Gramy')}>
        <input class="input qty" inputmode="decimal" bind:value={amount} required />
      </Field>
      <Field label={t('Jídlo dne')}>
        <select class="input" bind:value={meal}>
          {#each day?.meals ?? [] as m (m.meal)}<option value={m.meal}>{ts(m.label)}</option>{/each}
        </select>
      </Field>
      {#if preview}
        <dl class="prev">
          <div><dt>kcal</dt><dd>{kcal(preview.kcal)}</dd></div>
          <div><dt>{t('Bílkoviny')}</dt><dd>{g(preview.protein)} g</dd></div>
          <div><dt>{t('Sacharidy')}</dt><dd>{g(preview.carbs)} g</dd></div>
          <div><dt>{t('Tuky')}</dt><dd>{g(preview.fat)} g</dd></div>
        </dl>
        <p class="muted">
          {portion || chosen ? num(grams) + ' g · ' : ''}{t('{kcal} kcal na 100 g', { kcal: kcal(chosen ? chosen.per100.kcal : food.kcal) })}
          {#if preview.gl != null}· <span title={t('odhad z glykemického indexu surovin')}>{t('glykemická nálož ≈ {gl}', { gl: num(preview.gl) })}</span>{/if}
        </p>
      {/if}
      <div class="row">
        {#if editing}
          <Button variant="danger" icon="trash-2" onclick={() => editing && removeEntry(editing)}>{t('Smazat')}</Button>
        {/if}
        <Button variant="primary" type="submit" busy={saving} disabled={grams <= 0}>{editing ? t('Uložit') : t('Zapsat')}</Button>
      </div>
    </form>
  {/if}
</Sheet>

<Sheet open={sheet === 'edit'} title={editing?.name ?? ''} onclose={() => sheet === 'edit' && (sheet = '')}>
  <p class="muted">{t('Potravina už v databázi není, zápis jde jen smazat.')}</p>
  {#if editing}
    <div class="row"><Button variant="danger" icon="trash-2" onclick={() => editing && removeEntry(editing)}>{t('Smazat')}</Button></div>
  {/if}
</Sheet>

<Sheet open={sheet === 'scan'} title={t('Čárový kód')} onclose={() => sheet === 'scan' && (sheet = '')}>
  {#if sheet === 'scan'}
    <BarcodeScanner ondetect={byCode} />
  {/if}
  {#if looking}<p class="muted" aria-live="polite">{t('Hledám výrobek…')}</p>{/if}
</Sheet>

<Sheet open={sheet === 'label'} title={t('Štítek přes AI')} onclose={() => sheet === 'label' && (sheet = 'new')}>
  {#if sheet === 'label'}<LabelReader barcode={nf.barcode} onresult={labelRead} />{/if}
</Sheet>

<Sheet open={sheet === 'new'} title={t('Nová potravina')} onclose={() => sheet === 'new' && (sheet = '')}>
  <form onsubmit={createFood} class="nf">
    {#if fromLabel}
      <div class="wide">
        <Notice tone={nfWarn.length ? 'warn' : 'ok'}>
          {nfWarn.length ? t('Přečteno ze štítku. Zkontroluj zvýrazněné hodnoty:') : t('Přečteno ze štítku, hodnoty si spolu sedí. Před uložením je ještě projdi.')}
          {#if nfWarn.length}<ul class="warns">{#each nfWarn as w (w.message)}<li>{ts(w.message)}</li>{/each}</ul>{/if}
        </Notice>
      </div>
    {:else}
      <p class="muted">{t('Opiš hodnoty ze štítku, na 100 g.')}</p>
      {#if labelAvailable}<div class="wide"><Button size="sm" icon="camera" onclick={openLabel}>{t('Vyplnit z fotky štítku')}</Button></div>{/if}
    {/if}
    <Field label={t('Název')} required wide><input class="input" bind:value={nf.name} required maxlength="200" /></Field>
    <Field label={t('Značka')}><input class="input" bind:value={nf.brand} /></Field>
    <Field label={t('Čárový kód')}><input class="input" inputmode="numeric" bind:value={nf.barcode} /></Field>
    {#each FIELDS as [k, l, u] (k)}
      <Field label={`${l} (${u})`} required={k === 'kcal'}><input class={['input', { warn: warnField(k) }]} inputmode="decimal" bind:value={nf[k]} required={k === 'kcal'} aria-invalid={warnField(k) || undefined} /></Field>
    {/each}
    <Field label={t('Balení (g)')}><input class="input" inputmode="decimal" bind:value={nf.package_g} /></Field>
    <Field label={t('Porce')} hint={t('např. kelímek, plátek')}><input class="input" bind:value={nf.portion_name} /></Field>
    <Field label={t('Porce (g)')}><input class="input" inputmode="decimal" bind:value={nf.portion_g} /></Field>
    {#if nfError}<div class="wide"><Notice tone="bad">{nfError}</Notice></div>{/if}
    <div class="row wide"><Button variant="primary" type="submit">{t('Uložit a zapsat')}</Button></div>
  </form>
</Sheet>

{#if toast}
  <Toast message={toast.message} tone={toast.tone ?? 'info'} ondismiss={() => (toast = null)} />
{/if}

<style>
  .days {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    margin-bottom: var(--sp-4);
  }
  .days h2 {
    flex: 1;
    margin: 0;
    font-size: var(--fs-lg);
    text-align: center;
    text-transform: capitalize;
  }
  .days input {
    width: auto;
    order: 3;
  }
  @media (max-width: 640px) {
    .days input {
      display: none;
    }
  }
  .meals > :global(.card),
  :global(.sum) {
    margin: 0;
  }
  :global(.sum) {
    margin-bottom: var(--sp-4);
  }
  .big {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: var(--sp-3);
  }
  .big b {
    font-size: var(--fs-2xl);
    font-variant-numeric: tabular-nums;
  }
  @media (max-width: 480px) {
    .big b {
      font-size: var(--fs-xl);
    }
    .big .unit {
      display: none;
    }
  }
  .big .over {
    color: var(--warn);
  }
  .lbl {
    display: block;
    color: var(--muted);
    font-size: var(--fs-sm);
  }
  .unit {
    color: var(--muted);
    font-size: var(--fs-sm);
  }
  .meter {
    height: 8px;
    border-radius: var(--r-full);
    background: var(--surface-2);
    margin: var(--sp-3) 0;
    overflow: hidden;
  }
  .meter span {
    display: block;
    height: 100%;
    background: var(--accent);
    border-radius: var(--r-full);
  }
  .macros {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: var(--sp-2);
    margin: var(--sp-3) 0 var(--sp-2);
  }
  .macros dt {
    color: var(--muted);
    font-size: var(--fs-sm);
  }
  .macros dd {
    margin: 0;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }
  .macros small {
    display: block;
    color: var(--muted);
    font-weight: 400;
    font-size: var(--fs-xs);
  }
  .dot {
    display: inline-block;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    margin-right: 4px;
  }
  .p {
    background: var(--cat-1);
  }
  .c {
    background: var(--cat-2);
  }
  .f {
    background: var(--cat-3);
  }
  .bar {
    display: flex;
    gap: 2px;
    height: 6px;
  }
  .bar span {
    border-radius: 3px;
  }
  .meals {
    display: grid;
    gap: var(--sp-3);
    padding-bottom: 80px;
  }
  .mh {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    padding: var(--sp-3) var(--sp-4);
  }
  .mh h3 {
    margin: 0;
    font-size: var(--fs-base);
  }
  .mk {
    flex: 1;
    color: var(--muted);
    font-size: var(--fs-sm);
    font-variant-numeric: tabular-nums;
  }
  .entries,
  .hits {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .entries li + li,
  .hits li + li {
    border-top: 1px solid var(--line);
  }
  .entries {
    border-top: 1px solid var(--line);
  }
  .entry,
  .hits button {
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    width: 100%;
    min-height: 48px;
    padding: var(--sp-2) var(--sp-4);
    background: none;
    border: 0;
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: pointer;
  }
  .hits button {
    padding-inline: 0;
  }
  .entry:disabled {
    cursor: default;
  }
  .en {
    flex: 1;
    min-width: 0;
  }
  .en small {
    display: block;
    color: var(--muted);
    font-size: var(--fs-sm);
  }
  .en em {
    margin-left: var(--sp-2);
    font-style: normal;
    font-size: var(--fs-xs);
    color: var(--accent);
  }
  .ek {
    font-variant-numeric: tabular-nums;
  }
  .mf {
    padding: 0 var(--sp-2) var(--sp-2);
  }
  .fab {
    display: none;
  }
  @media (max-width: 860px) {
    .fab {
      display: grid;
    }
  }
  .fab {
    position: fixed;
    right: var(--sp-4);
    bottom: calc(var(--sp-4) + env(safe-area-inset-bottom));
    width: 56px;
    height: 56px;
    border-radius: 50%;
    border: 0;
    background: var(--accent);
    color: var(--on-accent);
    box-shadow: var(--shadow-3);
    place-items: center;
    cursor: pointer;
    z-index: 5;
  }
  @media (max-width: 860px) {
    .fab {
      bottom: calc(76px + env(safe-area-inset-bottom));
    }
  }
  .search {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    margin-bottom: var(--sp-3);
  }
  h4 {
    margin: var(--sp-4) 0 var(--sp-1);
    font-size: var(--fs-sm);
    color: var(--muted);
  }
  .muted {
    color: var(--muted);
    font-size: var(--fs-sm);
  }
  .new {
    display: flex;
    flex-wrap: wrap;
    gap: var(--sp-2);
    margin-top: var(--sp-4);
  }
  .nf :global(.input.warn) {
    border-color: var(--warn);
    background: var(--warn-soft);
  }
  .warns {
    margin: var(--sp-1) 0 0;
    padding-left: 1.2em;
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: var(--sp-2);
    margin-bottom: var(--sp-3);
  }
  .chips button {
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
  .chips small {
    color: var(--muted);
  }
  .amount,
  .nf {
    display: grid;
    gap: var(--sp-3);
  }
  .nf {
    grid-template-columns: 1fr 1fr;
  }
  .nf .muted,
  .wide {
    grid-column: 1 / -1;
  }
  .qty {
    font-size: var(--fs-xl);
  }
  .prev {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    margin: 0;
    text-align: center;
  }
  .prev dt {
    color: var(--muted);
    font-size: var(--fs-sm);
  }
  .prev dd {
    margin: 0;
    font-size: var(--fs-lg);
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }
  .row {
    display: flex;
    justify-content: flex-end;
    gap: var(--sp-2);
  }
</style>
