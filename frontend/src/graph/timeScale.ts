import { locale } from '../i18n';

export interface TimeTick {
  x: number;
  label: string;
  block?: string;
}

export interface SlotInput {
  block: number;
  stamp: number;
  count: number;
}

export interface TimeSlot {
  block: number;
  stamp: number;
  count: number;
  x: number;
  left: number;
  right: number;
}

export interface TimeScale {
  x: (stamp: number) => number;
  minX: number;
  maxX: number;
  ticks: TimeTick[];
  breaks: TimeTick[];
  slots: TimeSlot[];
  slotOf: (key: number) => TimeSlot | undefined;
}

export const TX_STEP = 10;
export const slotKey = (block: number, stamp: number): number => (block > 0 ? block : -stamp);

const SLOT_MIN = 64;
const BREAK_GAP = 56;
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

export function timeScale(inputs: SlotInput[], uniform = false): TimeScale | null {
  const sorted = inputs.filter((item) => item.stamp > 0).sort((a, b) => a.stamp - b.stamp || a.block - b.block);
  if (sorted.length === 0) return null;

  const gaps: number[] = [];
  for (let index = 1; index < sorted.length; index += 1) {
    const gap = sorted[index].stamp - sorted[index - 1].stamp;
    if (gap > 0) gaps.push(gap);
  }
  gaps.sort((a, b) => a - b);
  const median = Math.max(gaps.length > 0 ? gaps[Math.floor(gaps.length / 2)] : 1, 1);
  const cap = median * GAP_FACTOR;

  const widest = Math.max(SLOT_MIN, ...sorted.map((item) => (item.count + 1) * TX_STEP));
  const slots: TimeSlot[] = [];
  const breaks: TimeTick[] = [];
  let cursor = 0;
  sorted.forEach((item, index) => {
    if (index > 0) {
      const gap = item.stamp - sorted[index - 1].stamp;
      if (gap > cap) {
        breaks.push({ x: cursor + BREAK_GAP / 2, label: `+${span(gap)}` });
        cursor += BREAK_GAP;
      }
    }
    const width = uniform ? widest : Math.max(SLOT_MIN, (item.count + 1) * TX_STEP);
    slots.push({ block: item.block, stamp: item.stamp, count: item.count, x: cursor + width / 2, left: cursor, right: cursor + width });
    cursor += width;
  });

  const shift = cursor / 2;
  for (const slot of slots) {
    slot.x -= shift;
    slot.left -= shift;
    slot.right -= shift;
  }
  for (const gap of breaks) gap.x -= shift;

  const x = (stamp: number): number => {
    if (stamp <= slots[0].stamp) return slots[0].x;
    const last = slots[slots.length - 1];
    if (stamp >= last.stamp) return last.x;
    let low = 0;
    let high = slots.length - 1;
    while (high - low > 1) {
      const middle = (low + high) >> 1;
      if (slots[middle].stamp <= stamp) low = middle;
      else high = middle;
    }
    if (slots[low].stamp === stamp) return slots[low].x;
    const part = (stamp - slots[low].stamp) / Math.max(slots[high].stamp - slots[low].stamp, 1);
    return slots[low].x + part * (slots[high].x - slots[low].x);
  };

  const byKey = new Map<number, TimeSlot>();
  for (const slot of slots) byKey.set(slotKey(slot.block, slot.stamp), slot);

  const wide = slots[slots.length - 1].stamp - slots[0].stamp > 3 * 86_400;
  const ticks: TimeTick[] = [];
  const picked = new Set<number>();
  const steps = Math.min(TICKS, slots.length);
  for (let step = 0; step < steps; step += 1) {
    const index = steps === 1 ? 0 : Math.round((step * (slots.length - 1)) / (steps - 1));
    if (picked.has(index)) continue;
    picked.add(index);
    const slot = slots[index];
    ticks.push({
      x: slot.x,
      label: stampLabel(slot.stamp, wide),
      block: slot.block > 0 ? `#${slot.block.toLocaleString(locale())}` : undefined,
    });
  }

  return {
    x,
    minX: slots[0].x,
    maxX: slots[slots.length - 1].x,
    ticks,
    breaks,
    slots,
    slotOf: (key) => byKey.get(key),
  };
}
