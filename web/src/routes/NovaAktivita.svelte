<script lang="ts">
  import { get, post } from '../lib/api';
  import { navigate, link } from '../lib/router.svelte';
  import type { ActivityList } from '../lib/types';
  import { t } from '../lib/i18n.svelte';
  import { label } from '../lib/activity';

  let types = $state<{ id: string; label: string }[]>([]);
  let canWrite = $state(true);
  get<ActivityList>('/api/v1/aktivity?strana=1').then((d) => ((types = d.types), (canWrite = d.can_write)));

  const today = new Date();
  const iso = (d: Date) => `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
  let f = $state({ date: iso(today), time: '', type: 'running', name: '', distance_km: '', duration: '', avg_hr: '', max_hr: '', elevation_m: '', kcal: '' });
  let error = $state('');
  let busy = $state(false);

  async function save(e: SubmitEvent) {
    e.preventDefault();
    error = '';
    busy = true;
    try {
      const r = await post<{ id: string }>('/api/v1/aktivity', f);
      navigate('/aktivity/' + encodeURIComponent(r.id));
    } catch (err) {
      error = (err as Error).message;
    } finally {
      busy = false;
    }
  }
</script>

<a class="back" href="/app/aktivity" onclick={link}>← {t('Aktivity')}</a>
<h1>{t('Zapsat aktivitu')}</h1>
<p class="muted lead">{t('Pro trénink bez hodinek (posilovna, plavání v bazénu…). Aktivity z Garminu se zapisují samy.')}</p>

{#if !canWrite}
  <div class="card msg-err">{t('K zápisu aktivit nemáš oprávnění.')}</div>
{:else}
  <form class="card grid" onsubmit={save}>
    <label class="f">{t('Datum')}<input class="input" type="date" bind:value={f.date} required /></label>
    <label class="f">{t('Čas (nepovinný)')}<input class="input" type="time" bind:value={f.time} /></label>
    <label class="f">{t('Typ')}
      <select class="input" bind:value={f.type}>{#each types as ty (ty.id)}<option value={ty.id}>{label(ty.id)}</option>{/each}</select>
    </label>
    <label class="f wide">{t('Název (nepovinný)')}<input class="input" bind:value={f.name} maxlength="120" placeholder={t('podle typu')} /></label>
    <label class="f">{t('Vzdálenost (km)')}<input class="input" inputmode="decimal" bind:value={f.distance_km} placeholder="10,5" /></label>
    <label class="f">{t('Doba')}<input class="input" bind:value={f.duration} placeholder={t('45:00 nebo 1:05:00')} /></label>
    <label class="f">{t('Průměrný tep')}<input class="input" inputmode="numeric" bind:value={f.avg_hr} /></label>
    <label class="f">{t('Maximální tep')}<input class="input" inputmode="numeric" bind:value={f.max_hr} /></label>
    <label class="f">{t('Převýšení (m)')}<input class="input" inputmode="numeric" bind:value={f.elevation_m} /></label>
    <label class="f">kcal<input class="input" inputmode="numeric" bind:value={f.kcal} /></label>
    <div class="actions">
      <button class="btn btn-primary" disabled={busy}>{t('Uložit')}</button>
      <span class="muted small">{t('Vyplň aspoň vzdálenost nebo dobu.')}</span>
    </div>
    {#if error}<p class="msg-err wide" role="alert">{error}</p>{/if}
  </form>
{/if}

<style>
  .back {
    display: inline-block;
    color: var(--muted);
    text-decoration: none;
    font-size: 0.875rem;
    margin-bottom: 8px;
  }
  h1 {
    margin: 0 0 4px;
  }
  .lead {
    margin: 0 0 20px;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(min(180px, 100%), 1fr));
    gap: 14px;
    max-width: 760px;
  }
  .wide,
  .actions {
    grid-column: 1 / -1;
  }
  .actions {
    display: flex;
    gap: 12px;
    align-items: center;
    flex-wrap: wrap;
  }
  .small {
    font-size: 0.8125rem;
  }
  p {
    margin: 0;
  }
</style>
