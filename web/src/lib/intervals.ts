// Úseky intervalového tréninku z kol aktivity (#158) a jejich zápis ve tvaru, jakým se píše
// skutečnost do tabulky: „5:35 (TF 153) - 5:36 (TF 155) ~ 5:36“.
import type { Lap } from './types';
import { num, pace } from './format';

export type IntervalGroup = {
  /** Délka úseku slovně („1 km“, „400 m“); u jediné skupiny se do zápisu nepíše. */
  label: string;
  laps: Lap[];
  /** Průměrné tempo skupiny (celková vzdálenost / celkový čas) v m/s. */
  avgSpeed: number | null;
};

export type Intervals = {
  /** `watch` = úseky označily hodinky podle tréninku, `guess` = odhad podle tempa. */
  source: 'watch' | 'guess';
  groups: IntervalGroup[];
  /** Čísla kol, která jsou úseky. */
  work: Set<number>;
};

/** Typy kol, které jsou úsekem (hodinky: krok „interval“, u kroků bez typu „active“). */
const WORK = new Set(['INTERVAL', 'ACTIVE']);
/** O kolik musí být úsek při odhadu rychlejší než obě sousední kola. */
const GUESS_FASTER = 1.08;
/** Délky v jedné skupině se smí lišit nejvýš o tolik (GPS, úseky na čas). */
const GROUP_SPREAD = 1.15;

/** Najde úseky; `null`, když aktivita není intervalová (méně než dva úseky). */
export function findIntervals(laps: Lap[]): Intervals | null {
  const typed = laps.filter((l) => l.intensity);
  const structured = typed.some((l) => WORK.has(l.intensity!)) && typed.some((l) => !WORK.has(l.intensity!));
  let work: Lap[];
  let source: Intervals['source'];
  if (structured) {
    work = laps.filter((l) => l.intensity && WORK.has(l.intensity));
    source = 'watch';
  } else {
    // bez struktury: úsek je kolo výrazně rychlejší než obě sousední (rozklus a výklus nikdy)
    const sp = laps.map((l) => l.avg_speed ?? 0);
    work = laps.filter((_, i) => i > 0 && i < laps.length - 1 && sp[i] > 0 && sp[i] >= GUESS_FASTER * Math.max(sp[i - 1], sp[i + 1]));
    source = 'guess';
  }
  if (work.length < 2) return null;
  return { source, groups: groupByDistance(work), work: new Set(work.map((l) => l.lap)) };
}

/** Skupiny podle délky úseku v pořadí prvního výskytu (rovinky zvlášť od úseků po kilometru). */
function groupByDistance(work: Lap[]): IntervalGroup[] {
  const sorted = [...new Set(work.map((l) => l.distance_m ?? 0))].sort((a, b) => a - b);
  // hranice skupin: nová skupina, když je délka o víc než GROUP_SPREAD delší než nejkratší ve skupině
  const bucketOf = new Map<number, number>();
  let start = sorted[0] ?? 0;
  let bucket = 0;
  for (const d of sorted) {
    if (d > start * GROUP_SPREAD && d - start > 5) {
      bucket++;
      start = d;
    }
    bucketOf.set(d, bucket);
  }
  const groups = new Map<number, Lap[]>();
  for (const l of work) {
    const b = bucketOf.get(l.distance_m ?? 0)!;
    groups.set(b, [...(groups.get(b) ?? []), l]);
  }
  return [...groups.values()].map((ls) => {
    const dist = ls.reduce((s, l) => s + (l.distance_m ?? 0), 0);
    const time = ls.reduce((s, l) => s + (l.duration_s ?? 0), 0);
    const avgSpeed = dist > 0 && time > 0 ? dist / time : null;
    return { label: distLabel(median(ls.map((l) => l.distance_m ?? 0))), laps: ls, avgSpeed };
  });
}

function median(v: number[]): number {
  const s = [...v].sort((a, b) => a - b);
  return s.length % 2 ? s[(s.length - 1) / 2] : (s[s.length / 2 - 1] + s[s.length / 2]) / 2;
}

function distLabel(m: number): string {
  if (m <= 0) return '';
  if (m < 1000) return `${Math.round(m / 10) * 10} m`;
  const k = Math.round(m / 50) * 50;
  return `${num(k / 1000, k % 1000 === 0 ? 0 : k % 100 === 0 ? 1 : 2)} km`;
}

/** Jeden úsek: „5:35 (TF 153)“, bez tepu jen tempo. */
export function lapText(l: Lap): string {
  return l.avg_hr != null ? `${pace(l.avg_speed)} (TF ${Math.round(l.avg_hr)})` : pace(l.avg_speed);
}

/** Zápis do tabulky: řádek na skupinu, u více skupin s délkou úseku, u více úseků průměrné tempo. */
export function sheetText(iv: Intervals): string {
  const many = iv.groups.length > 1;
  return iv.groups
    .map((g) => {
      const line = g.laps.map(lapText).join(' - ');
      const avg = g.laps.length > 1 && g.avgSpeed ? ` ~ ${pace(g.avgSpeed)}` : '';
      return `${many && g.label ? `${g.label}: ` : ''}${line}${avg}`;
    })
    .join('\n');
}

// ---------- ostatní běhy (#180) ----------

/** Názvy částí strukturovaného běhu podle typu kola z hodinek. */
const PART: Record<string, string> = {
  WARMUP: 'rozklus',
  COOLDOWN: 'výklus',
  INTERVAL: 'úsek',
  ACTIVE: 'běh',
  RECOVERY: 'meziklus',
  REST: 'pauza',
};
/** Kratší kola (dobíhající zbytek, omylem stisknuté Lap) se do mezičasů nepíšou. */
const MIN_SPLIT = 200;

type Sum = { dist: number; time: number; speed: number | null; hr: number | null };

/** Součet kol: tempo z celkové vzdálenosti a času, tep vážený časem. */
function sum(laps: Lap[]): Sum {
  const dist = laps.reduce((s, l) => s + (l.distance_m ?? 0), 0);
  const time = laps.reduce((s, l) => s + (l.duration_s ?? 0), 0);
  const withHr = laps.filter((l) => l.avg_hr != null && l.duration_s);
  const hrTime = withHr.reduce((s, l) => s + l.duration_s!, 0);
  const hr = hrTime > 0 ? withHr.reduce((s, l) => s + l.avg_hr! * l.duration_s!, 0) / hrTime : null;
  return { dist, time, speed: dist > 0 && time > 0 ? dist / time : null, hr };
}

function sumText(s: Sum): string {
  return s.hr != null ? `${pace(s.speed)} (TF ${Math.round(s.hr)})` : pace(s.speed);
}

function clockShort(sec: number): string {
  const s = Math.round(sec);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const ss = String(s % 60).padStart(2, '0');
  return h ? `${h}:${String(m).padStart(2, '0')}:${ss}` : `${m}:${ss}`;
}

export type RunTotals = { distance_m: number | null; duration_s: number | null; avg_hr: number | null };

/**
 * Zápis do tabulky pro běh bez intervalů (dlouhý, volný, tempový): souhrn, pak části podle hodinek
 * (rozklus, úsek, výklus…), nebo u běhu bez struktury poloviny a mezičasy po kolech.
 */
export function runSheet(laps: Lap[], total: RunTotals): string {
  const lines: string[] = [];
  const all = sum(laps);
  const dist = total.distance_m ?? all.dist;
  const time = total.duration_s ?? all.time;
  const hr = total.avg_hr ?? all.hr;
  if (dist > 0 && time > 0) {
    const s: Sum = { dist, time, speed: dist / time, hr };
    lines.push(`${num(dist / 1000, dist >= 10000 ? 1 : 2)} km, ${clockShort(time)} ~ ${sumText(s)}`);
  }
  const kinds = new Set(laps.map((l) => l.intensity).filter(Boolean));
  if (kinds.size > 1) {
    // části po sobě jdoucích kol stejného typu
    const parts: { kind: string; laps: Lap[] }[] = [];
    for (const l of laps) {
      const k = l.intensity ?? 'ACTIVE';
      if (parts.length && parts[parts.length - 1].kind === k) parts[parts.length - 1].laps.push(l);
      else parts.push({ kind: k, laps: [l] });
    }
    for (const p of parts) {
      const s = sum(p.laps);
      const name = PART[p.kind] ?? p.kind.toLowerCase();
      if (p.kind === 'REST' || s.dist < 50) {
        lines.push(`${name} ${clockShort(s.time)}`);
      } else {
        lines.push(`${name} ${distLabel(s.dist)}: ${sumText(s)}`);
      }
    }
  } else {
    const splits = laps.filter((l) => (l.distance_m ?? 0) >= MIN_SPLIT);
    if (splits.length >= 4) {
      // poloviny po celých kolech podle vzdálenosti (je vidět stoupání tepu)
      let acc = 0;
      const half = all.dist / 2;
      const first: Lap[] = [];
      const second: Lap[] = [];
      for (const l of laps) {
        (acc + (l.distance_m ?? 0) / 2 <= half ? first : second).push(l);
        acc += l.distance_m ?? 0;
      }
      if (first.length && second.length) lines.push(`1. polovina ${sumText(sum(first))}, 2. polovina ${sumText(sum(second))}`);
    }
    if (splits.length >= 2) lines.push(`po kolech: ${splits.map(lapText).join(' - ')}`);
  }
  return lines.join('\n');
}
