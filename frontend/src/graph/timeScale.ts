export interface TimeTick {
  x: number;
  label: string;
}

export interface TimeScale {
  x: (stamp: number) => number;
  minX: number;
  maxX: number;
  ticks: TimeTick[];
  breaks: TimeTick[];
}

const TICKS = 9;
const GAP_FACTOR = 6;

function span(seconds: number): string {
  if (seconds >= 86_400) return `${Math.round(seconds / 86_400)}d`;
  if (seconds >= 3_600) return `${Math.round(seconds / 3_600)}h`;
  return `${Math.max(1, Math.round(seconds / 60))}m`;
}

function pad(value: number): string {
  return String(value).padStart(2, '0');
}

function stampLabel(stamp: number, wide: boolean): string {
  const date = new Date(stamp * 1000);
  const day = `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
  return wide ? day : `${day} ${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

export function timeScale(stamps: number[], width: number): TimeScale | null {
  const sorted = [...new Set(stamps.filter((stamp) => stamp > 0))].sort((a, b) => a - b);
  if (sorted.length === 0) return null;
  if (sorted.length === 1) {
    return {
      x: () => 0,
      minX: 0,
      maxX: 0,
      ticks: [{ x: 0, label: stampLabel(sorted[0], false) }],
      breaks: [],
    };
  }

  const gaps = sorted.slice(1).map((stamp, index) => stamp - sorted[index]);
  const ordered = [...gaps].sort((a, b) => a - b);
  const median = Math.max(ordered[Math.floor(ordered.length / 2)], 1);
  const cap = median * GAP_FACTOR;

  const offsets = [0];
  const breaks: Array<{ at: number; gap: number }> = [];
  for (let index = 0; index < gaps.length; index += 1) {
    const gap = gaps[index];
    const kept = Math.min(gap, cap);
    offsets.push(offsets[index] + kept);
    if (gap > cap) breaks.push({ at: offsets[index] + kept / 2, gap });
  }
  const total = offsets[offsets.length - 1] || 1;
  const toX = (offset: number) => (offset / total - 0.5) * width;

  const x = (stamp: number): number => {
    if (stamp <= sorted[0]) return toX(0);
    if (stamp >= sorted[sorted.length - 1]) return toX(total);
    let low = 0;
    let high = sorted.length - 1;
    while (high - low > 1) {
      const middle = (low + high) >> 1;
      if (sorted[middle] <= stamp) low = middle;
      else high = middle;
    }
    const part = (stamp - sorted[low]) / Math.max(sorted[high] - sorted[low], 1);
    return toX(offsets[low] + part * (offsets[high] - offsets[low]));
  };

  const stampAt = (offset: number): number => {
    let index = 0;
    while (index < offsets.length - 2 && offsets[index + 1] < offset) index += 1;
    const from = offsets[index];
    const to = offsets[index + 1];
    const part = to > from ? (offset - from) / (to - from) : 0;
    return sorted[index] + part * (sorted[index + 1] - sorted[index]);
  };

  const wide = sorted[sorted.length - 1] - sorted[0] > 3 * 86_400;
  const ticks: TimeTick[] = [];
  for (let step = 0; step < TICKS; step += 1) {
    const offset = (total * step) / (TICKS - 1);
    ticks.push({ x: toX(offset), label: stampLabel(Math.round(stampAt(offset)), wide) });
  }

  return {
    x,
    minX: toX(0),
    maxX: toX(total),
    ticks,
    breaks: breaks.map((item) => ({ x: toX(item.at), label: `+${span(item.gap)}` })),
  };
}
