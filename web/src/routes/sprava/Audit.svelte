<script lang="ts">
  import { Notice, PageHeader, Skeleton } from '../../lib/ui';
  import { locale, t } from '../../lib/i18n.svelte';
  import { get } from '../../lib/api';
  import SettingsTabs from '../../components/SettingsTabs.svelte';

  type Event = { ts: number; user: string; ip: string; action: string; detail: string };
  let events = $state<Event[] | null>(null);
  let error = $state('');
  let q = $state('');
  get<{ events: Event[] }>('/api/v1/audit').then((d) => (events = d.events), (e) => (error = e.message));

  const shown = $derived.by(() => {
    const s = q.trim().toLowerCase();
    if (!events || !s) return events ?? [];
    return events.filter((e) => [e.user, e.ip, e.action, e.detail].some((x) => x.toLowerCase().includes(s)));
  });
  const when = (ts: number) => new Date(ts * 1000).toLocaleString(locale(), { day: 'numeric', month: 'numeric', year: 'numeric', hour: '2-digit', minute: '2-digit', second: '2-digit' });
  const tone = (a: string) => (/selhal|zablok|neplatn|chyb/.test(a) ? 'bad' : /prihlas|login/.test(a) ? 'info' : '');
</script>

<SettingsTabs />

<PageHeader title={t('Audit')} subtitle={t('Posledních 300 událostí: přihlášení, změny účtů, tokenů a modulů, ruční spuštění.')}>
  {#snippet actions()}
    <input class="input" type="search" placeholder={t('Hledat (uživatel, akce, detail)')} aria-label={t('Hledat v auditu')} bind:value={q} />
  {/snippet}
</PageHeader>

{#if error}
  <Notice tone="bad">{t('Audit nejde načíst: {chyba}', { chyba: error })}</Notice>
{:else if !events}
  <div aria-busy="true"><Skeleton height="400px" /></div>
{:else}
  <section class="card">
    {#if !shown.length}
      <p class="muted">{events.length ? t('Nic neodpovídá hledání.') : t('Zatím žádné události.')}</p>
    {:else}
      <div class="scroll-x">
        <table class="tbl">
          <thead><tr><th>{t('Kdy')}</th><th>{t('Kdo')}</th><th>{t('Odkud')}</th><th>{t('Akce')}</th><th>{t('Detail')}</th></tr></thead>
          <tbody>
            {#each shown as e, i (i)}
              <tr>
                <td class="nw muted">{when(e.ts)}</td>
                <td class="nw">{e.user}</td>
                <td class="nw muted">{e.ip}</td>
                <td class="nw"><span class={['act', tone(e.action)]}>{e.action}</span></td>
                <td class="detail">{e.detail}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {/if}
  </section>
{/if}

<style>
  .nw {
    white-space: nowrap;
  }
  .act {
    font-family: var(--font-mono, monospace);
    font-size: var(--fs-sm);
    padding: 1px 6px;
    border-radius: var(--r-xs);
    background: var(--line-soft);
  }
  .act.bad {
    background: color-mix(in srgb, var(--bad) 14%, transparent);
    color: var(--bad);
  }
  .act.info {
    background: color-mix(in srgb, var(--info) 14%, transparent);
  }
  .detail {
    color: var(--text-2);
    word-break: break-word;
  }
</style>
