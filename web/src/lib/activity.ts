// Typy a skupiny aktivit: popisky a ikony (SVG cesty, 24×24, tah).
import { t } from './i18n.svelte';

/** Popisky typů aktivit v jazyce rozhraní (#217). */
const typeLabels = (): Record<string, string> => ({
  running: t('Běh'),
  trail_running: t('Trailový běh'),
  treadmill_running: t('Běh na pásu'),
  track_running: t('Dráha'),
  cycling: t('Kolo'),
  road_biking: t('Silniční kolo'),
  mountain_biking: t('Horské kolo'),
  indoor_cycling: t('Kolo uvnitř'),
  swimming: t('Plavání'),
  lap_swimming: t('Bazén'),
  open_water_swimming: t('Volná voda'),
  strength_training: t('Posilování'),
  walking: t('Chůze'),
  hiking: t('Turistika'),
  other: t('Jiné'),
});

/** Skupiny aktivit pro filtr. */
export const groups = (): { id: string; label: string }[] => [
  { id: 'beh', label: t('Běh') },
  { id: 'kolo', label: t('Kolo') },
  { id: 'plavani', label: t('Plavání') },
  { id: 'chuze', label: t('Chůze') },
  { id: 'posilovani', label: t('Posilování') },
  { id: 'jine', label: t('Jiné') },
];

export const icons: Record<string, string> = {
  beh: 'M13.5 3.5a1.5 1.5 0 1 0 3 0 1.5 1.5 0 0 0-3 0M8 21l3-6 3 3 2 5M6 12l3-4 4 1 3 3',
  kolo: 'M5.5 17.5m-3.5 0a3.5 3.5 0 1 0 7 0a3.5 3.5 0 1 0-7 0M18.5 17.5m-3.5 0a3.5 3.5 0 1 0 7 0a3.5 3.5 0 1 0-7 0M15 6a1 1 0 1 0 2 0a1 1 0 1 0-2 0M12 17.5V14l-3-3 4-3 2 3h2',
  plavani: 'M2 18c2 1.5 4 1.5 6 0s4-1.5 6 0 4 1.5 6 0M2 14c2 1.5 4 1.5 6 0s4-1.5 6 0 4 1.5 6 0M15 5a1.5 1.5 0 1 0 3 0a1.5 1.5 0 1 0-3 0M7 11l4-4 3 3',
  chuze: 'M13 4a1.5 1.5 0 1 0 3 0a1.5 1.5 0 1 0-3 0M9 21l2-6 2 2v4M7 12l2-3 3 1 2 3 3 1',
  posilovani: 'M6 7v10M18 7v10M3 10v4M21 10v4M6 12h12',
  jine: 'M12 12m-8 0a8 8 0 1 0 16 0a8 8 0 1 0-16 0M12 8v4l3 2',
};

export function label(type: string): string {
  return typeLabels()[type] ?? type.replace(/_/g, ' ');
}

export const isRun = (group: string) => group === 'beh';
