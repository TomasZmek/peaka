// Pocit z aktivity (#248, #325): typ, popisky a zápis pro tabulku trenéra.
import { t } from './i18n.svelte';

export type Health = 'stomach' | 'ill' | 'pain' | 'fatigue' | 'other';
export type Changed = '' | 'health' | 'time' | 'weather' | 'motivation' | 'other';

export type Feel = {
  rpe: number | null;
  feeling: string;
  /** activity = zapsáno u aktivity, garmin = jen sebehodnocení z hodinek, plan = z položky plánu */
  source: 'activity' | 'garmin' | 'plan';
  rpe_source?: '' | 'activity' | 'garmin' | 'plan';
  /** pocit z hodinek 0–100 */
  garmin_feel?: number | null;
  health?: Health[];
  pain_where?: string;
  changed?: Changed;
};

export const HEALTH: Health[] = ['stomach', 'ill', 'pain', 'fatigue', 'other'];
export const CHANGED: Exclude<Changed, ''>[] = ['health', 'time', 'weather', 'motivation', 'other'];

export function healthLabel(h: Health): string {
  return {
    stomach: t('žaludek a zažívání'),
    ill: t('nachlazení, nemoc'),
    pain: t('bolest'),
    fatigue: t('únava'),
    other: t('jiné potíže'),
  }[h];
}

export function changedLabel(c: Changed): string {
  return {
    '': '',
    health: t('zdravotní potíže'),
    time: t('čas'),
    weather: t('počasí'),
    motivation: t('motivace'),
    other: t('jiný důvod'),
  }[c];
}

// popisy se skládají až při volání, ať platí jazyk načtený po startu
const rpeWords = (): Record<number, string> => ({
  1: t('velmi lehké'),
  3: t('lehké'),
  5: t('středně těžké'),
  7: t('těžké'),
  9: t('velmi těžké'),
  10: t('maximum'),
});
export const rpeWord = (n: number) => {
  const w = rpeWords();
  return w[n] ?? w[n - 1] ?? '';
};

/** Pocit z hodinek Garmin (0, 25, 50, 75, 100). */
export function garminFeelLabel(v: number): string {
  const k = Math.round(v / 25);
  return [t('velmi slabě'), t('slabě'), t('normálně'), t('silně'), t('velmi silně')][Math.max(0, Math.min(4, k))];
}

/** Zdravotní potíže jako text („bolest (lýtko), únava“). */
export function healthText(f: Feel): string {
  return (f.health ?? []).map((h) => (h === 'pain' && f.pain_where ? `${healthLabel(h)} (${f.pain_where})` : healthLabel(h))).join(', ');
}

/** Zápis pocitu pro tabulku trenéra (#325); prázdný, když není co zapsat. Z plánu se nepřebírá. */
export function feelSheet(f: Feel | null): string {
  if (!f || f.source === 'plan') return '';
  const parts: string[] = [];
  if (f.rpe != null) parts.push(t('RPE {rpe}/10 ({slovo})', { rpe: f.rpe, slovo: rpeWord(Math.round(f.rpe)) }));
  const h = healthText(f);
  if (h) parts.push(t('Potíže: {potize}', { potize: h }));
  if (f.changed) parts.push(t('Upraveno kvůli: {duvod}', { duvod: changedLabel(f.changed) }));
  const head = parts.join(' · ');
  const note = f.feeling.trim();
  return [head, note].filter(Boolean).join('\n');
}
