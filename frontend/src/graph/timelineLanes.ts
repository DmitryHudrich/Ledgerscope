import type { GraphLink, GraphNode } from './model';

const MIN_GAP = 26;
const MAX_GAP = 48;
const MARGIN = 120;
const PASSES = 4;

export function laneGap(nodes: GraphNode[]): number {
  if (nodes.length === 0) return MIN_GAP;
  const radii = nodes.map((node) => node.r).sort((a, b) => a - b);
  const typical = radii[Math.min(radii.length - 1, Math.floor(radii.length * 0.9))];
  return Math.min(MAX_GAP, Math.max(MIN_GAP, typical * 2 + 8));
}

export function assignLanes(
  nodes: GraphNode[],
  links: GraphLink[],
  gap: number,
  xOf: (stamp: number) => number,
  unknownX: number,
): Map<string, number> {
  const spans = new Map<string, { min: number; max: number }>();
  const widen = (id: string, value: number) => {
    const span = spans.get(id);
    if (!span) spans.set(id, { min: value, max: value });
    else {
      if (value < span.min) span.min = value;
      if (value > span.max) span.max = value;
    }
  };
  for (const node of nodes) widen(node.id, node.firstSeen > 0 ? xOf(node.firstSeen) : unknownX);
  const neighbours = new Map<string, string[]>();
  for (const link of links) {
    const a = link.source.id;
    const b = link.target.id;
    for (const edge of link.txs) {
      if (!edge.timestamp) continue;
      const value = xOf(edge.timestamp);
      widen(a, value);
      widen(b, value);
    }
    if (a === b) continue;
    const listA = neighbours.get(a);
    if (listA) listA.push(b);
    else neighbours.set(a, [b]);
    const listB = neighbours.get(b);
    if (listB) listB.push(a);
    else neighbours.set(b, [a]);
  }

  const order = [...nodes].sort((a, b) => {
    const left = spans.get(a.id)?.min ?? 0;
    const right = spans.get(b.id)?.min ?? 0;
    return left - right || b.degree - a.degree || (a.id < b.id ? -1 : 1);
  });

  let lanes = new Map<string, number>();
  for (let pass = 0; pass < PASSES; pass += 1) {
    const end = new Map<number, number>();
    const next = new Map<string, number>();
    for (const node of order) {
      const span = spans.get(node.id) ?? { min: 0, max: 0 };
      let sum = 0;
      let count = 0;
      for (const id of neighbours.get(node.id) ?? []) {
        const lane = pass === 0 ? next.get(id) : (next.get(id) ?? lanes.get(id));
        if (lane === undefined) continue;
        sum += lane;
        count += 1;
      }
      const wanted = count > 0 ? Math.round(sum / count) : 0;
      const free = (lane: number): boolean => (end.get(lane) ?? -Infinity) + MARGIN < span.min;
      let chosen = wanted;
      for (let step = 0; step <= order.length; step += 1) {
        if (free(wanted - step)) {
          chosen = wanted - step;
          break;
        }
        if (free(wanted + step)) {
          chosen = wanted + step;
          break;
        }
      }
      end.set(chosen, span.max);
      next.set(node.id, chosen);
    }
    lanes = next;
  }

  const placed = new Map<string, number>();
  for (const [id, lane] of lanes) placed.set(id, lane * gap);
  return placed;
}
