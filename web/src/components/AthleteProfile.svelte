<script lang="ts">
  // Profil sportovce (#244): údaje z Garminu a ruční přepis. Ruční hodnota má přednost, u každé je vidět zdroj;
  // smazání ruční hodnoty vrátí Garmin.
  import { Badge, Button, Card, Field, Notice, Skeleton } from '../lib/ui';
  import { get, put } from '../lib/api';
  import { t, tn } from '../lib/i18n.svelte';
  import { num } from '../lib/format';

  type FieldValue = { value: string | number; source: string; since: string };
  type Profile = { fields: Record<string, FieldValue>; age: number | null; garmin: Record<string, string | number> };

  const FIELDS: { key: string; label: string; unit?: string; kind: 'num' | 'date' | 'gender' | 'pace' }[] = [
    { key: 'gender', label: t('Pohlaví'), kind: 'gender' },
    { key: 'birth_date', label: t('Datum narození'), kind: 'date' },
    { key: 'height_cm', label: t('Výška'), unit: 'cm', kind: 'num' },
    { key: 'weight_kg', label: t('Váha'), unit: 'kg', kind: 'num' },
    { key: 'max_hr', label: t('Maximální tep'), unit: 'bpm', kind: 'num' },
    { key: 'resting_hr', label: t('Klidový tep'), unit: 'bpm', kind: 'num' },
    { key: 'lt_hr', label: t('Tep na laktátovém prahu'), unit: 'bpm', kind: 'num' },
    { key: 'lt_pace_s', label: t('Tempo na laktátovém prahu'), unit: '/km', kind: 'pace' },
    { key: 'vo2max', label: t('VO2max'), kind: 'num' },
  ];

  let { canEdit = true }: { canEdit?: boolean } = $props();

  let p = $state<Profile | null>(null);
  let error = $state('');
  let editing = $state(false);
  let form = $state<Record<string, string>>({});
  let formError = $state('');
  let busy = $state(false);

  $effect(() => {
    get<Profile>('/api/v1/ucet/profil')
      .then((d) => (p = d))
      .catch((e) => (error = e.message));
  });

  const pace = (s: number) => `${Math.floor(s / 60)}:${String(Math.round(s % 60)).padStart(2, '0')}`;
  const parsePace = (v: string) => {
    const m = v.trim().match(/^(\d{1,2}):(\d{2})$/);
    return m ? Number(m[1]) * 60 + Number(m[2]) : v;
  };
  function show(key: string, v: string | number | undefined): string {
    if (v == null || v === '') return '–';
    const f = FIELDS.find((x) => x.key === key)!;
    if (f.kind === 'gender') return v === 'female' ? t('žena') : t('muž');
    if (f.kind === 'date') return new Date(String(v)).toLocaleDateString();
    if (f.kind === 'pace') return pace(Number(v));
    return num(Number(v), Number(v) % 1 ? 1 : 0);
  }
  function sourceLabel(s: string): string {
    return { manual: t('ručně'), 'garmin-bridge': t('Garmin'), zones: t('ze zón Garminu'), health: t('průměr 14 dní') }[s] ?? s;
  }
  function startEdit() {
    if (!p) return;
    form = Object.fromEntries(
      FIELDS.map((f) => {
        const fv = p!.fields[f.key];
        const manual = fv?.source === 'manual' ? fv.value : '';
        return [f.key, manual === '' ? '' : f.kind === 'pace' ? pace(Number(manual)) : String(manual)];
      }),
    );
    formError = '';
    editing = true;
  }
  async function save(e: SubmitEvent) {
    e.preventDefault();
    if (!p) return;
    busy = true;
    formError = '';
    // prázdné pole = bez ruční hodnoty (platí Garmin); posílají se jen změny
    const body: Record<string, string | number | null> = {};
    for (const f of FIELDS) {
      const old = p.fields[f.key]?.source === 'manual' ? p.fields[f.key].value : '';
      const raw = form[f.key]?.trim() ?? '';
      const val = raw === '' ? null : f.kind === 'pace' ? parsePace(raw) : raw;
      if (String(val ?? '') !== String(old ?? '')) body[f.key] = val;
    }
    try {
      if (Object.keys(body).length) p = await put<Profile>('/api/v1/ucet/profil', body);
      editing = false;
    } catch (err) {
      formError = (err as Error).message;
    } finally {
      busy = false;
    }
  }
</script>

<Card title={t('Profil sportovce')} sub={t('Údaje z Garminu pro výpočty (zóny, BMI, analýza). Ruční hodnota má přednost před Garminem.')}>
  {#snippet actions()}
    {#if p && !editing && canEdit}<Button size="sm" icon="pencil" onclick={startEdit}>{t('Upravit')}</Button>{/if}
  {/snippet}
  {#if error}
    <Notice tone="bad">{t('Profil nejde načíst: {chyba}', { chyba: error })}</Notice>
  {:else if !p}
    <Skeleton height="160px" />
  {:else if editing}
    <form class="grid" onsubmit={save}>
      {#each FIELDS as f (f.key)}
        <Field label={f.unit ? `${f.label} (${f.unit})` : f.label} hint={p.garmin[f.key] != null ? t('Garmin: {hodnota}', { hodnota: show(f.key, p.garmin[f.key]) }) : ''}>
          {#if f.kind === 'gender'}
            <select class="input" bind:value={form[f.key]}>
              <option value="">{t('podle Garminu')}</option>
              <option value="male">{t('muž')}</option>
              <option value="female">{t('žena')}</option>
            </select>
          {:else if f.kind === 'date'}
            <input class="input" type="date" bind:value={form[f.key]} />
          {:else}
            <input class="input" inputmode={f.kind === 'pace' ? 'text' : 'decimal'} bind:value={form[f.key]} placeholder={f.kind === 'pace' ? '4:30' : t('podle Garminu')} />
          {/if}
        </Field>
      {/each}
      <div class="acts">
        <Button variant="primary" type="submit" {busy}>{t('Uložit')}</Button>
        <Button variant="ghost" type="button" onclick={() => (editing = false)}>{t('Zrušit')}</Button>
      </div>
    </form>
    {#if formError}<p class="msg-err" role="alert">{formError}</p>{/if}
    <p class="muted small">{t('Prázdné pole = hodnota z Garminu.')}</p>
  {:else}
    <dl class="grid view">
      {#each FIELDS as f (f.key)}
        <div class="item">
          <dt>{f.label}</dt>
          <dd>
            <b class="num">{show(f.key, p.fields[f.key]?.value)}</b>{#if p.fields[f.key] && f.unit}<small>&nbsp;{f.unit}</small>{/if}
            {#if f.key === 'birth_date' && p.age != null}<small class="muted"> · {tn('{n} rok', '{n} roky', p.age)}</small>{/if}
          </dd>
          {#if p.fields[f.key]}<Badge tone={p.fields[f.key].source === 'manual' ? 'accent' : ''}>{sourceLabel(p.fields[f.key].source)}</Badge>{/if}
        </div>
      {/each}
    </dl>
  {/if}
</Card>

<style>
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(200px, 1fr));
    gap: var(--sp-3) var(--sp-4);
    margin: 0;
  }
  .view {
    grid-template-columns: repeat(auto-fill, minmax(140px, 1fr));
  }
  .item {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 2px;
  }
  dt {
    font-size: var(--fs-sm);
    color: var(--text-2);
  }
  dd {
    margin: 0;
    font-size: var(--fs-lg);
  }
  dd small {
    font-size: var(--fs-sm);
  }
  .acts {
    display: flex;
    gap: var(--sp-2);
    align-items: end;
  }
  .small {
    font-size: var(--fs-sm);
    margin: var(--sp-2) 0 0;
  }
</style>
