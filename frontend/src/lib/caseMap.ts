import { forceCollide, forceLink, forceManyBody, forceSimulation, forceX, forceY, type SimulationNodeDatum } from 'd3-force';

import type { CanvasPreview } from '../api/cases';

export const CARD = { width: 188, height: 132 } as const;
export const THUMB = { width: 164, height: 72 } as const;
const MARGIN = 28;
const TICKS = 260;
const MIN_WIDTH = 720;
const MIN_HEIGHT = 440;

export interface MapLink {
  from: string;
  to: string;
  shared: number;
}

export interface CaseMapLayout {
  width: number;
  height: number;
  places: Map<string, { x: number; y: number }>;
}

interface Card extends SimulationNodeDatum {
  id: string;
}

export function mapLinks(shared: Map<string, string[]>): MapLink[] {
  const links = new Map<string, MapLink>();
  for (const canvases of shared.values()) {
    const sorted = [...canvases].sort();
    sorted.forEach((from, at) => {
      for (const to of sorted.slice(at + 1)) {
        const key = `${from}|${to}`;
        const known = links.get(key);
        if (known) known.shared += 1;
        else links.set(key, { from, to, shared: 1 });
      }
    });
  }
  return [...links.values()];
}

export function layoutMap(ids: string[], links: MapLink[]): CaseMapLayout {
  const ring = Math.max(CARD.width, (ids.length * CARD.width) / 5);
  const cards: Card[] = ids.map((id, at) => {
    const angle = (at / ids.length) * Math.PI * 2 - Math.PI / 2;
    return { id, x: ids.length === 1 ? 0 : Math.cos(angle) * ring, y: ids.length === 1 ? 0 : Math.sin(angle) * ring * 0.6 };
  });
  const known = new Set(ids);
  forceSimulation(cards)
    .force('link', forceLink<Card, { source: string; target: string }>(
      links.filter((link) => known.has(link.from) && known.has(link.to)).map((link) => ({ source: link.from, target: link.to })),
    ).id((card) => card.id).distance(CARD.width * 1.6).strength(0.3))
    .force('charge', forceManyBody().strength(-500))
    .force('collide', forceCollide(Math.hypot(CARD.width, CARD.height) / 2 + 14).iterations(3))
    .force('x', forceX(0).strength(0.05))
    .force('y', forceY(0).strength(0.11))
    .stop()
    .tick(TICKS);

  const xs = cards.map((card) => card.x ?? 0);
  const ys = cards.map((card) => card.y ?? 0);
  const [left, right] = cards.length > 0 ? [Math.min(...xs), Math.max(...xs)] : [0, 0];
  const [top, bottom] = cards.length > 0 ? [Math.min(...ys), Math.max(...ys)] : [0, 0];
  const width = Math.max(MIN_WIDTH, right - left + CARD.width + MARGIN * 2);
  const height = Math.max(MIN_HEIGHT, bottom - top + CARD.height + MARGIN * 2);
  return {
    width,
    height,
    places: new Map(cards.map((card, at) => [card.id, {
      x: xs[at] - (left + right) / 2 + width / 2,
      y: ys[at] - (top + bottom) / 2 + height / 2,
    }])),
  };
}

export function thumbnail(preview: CanvasPreview): Array<[number, number]> {
  const xs = preview.points.map(([x]) => x);
  const ys = preview.points.map(([, y]) => y);
  if (xs.length === 0) return [];
  const [left, right, top, bottom] = [Math.min(...xs), Math.max(...xs), Math.min(...ys), Math.max(...ys)];
  const scale = Math.min((THUMB.width - 12) / Math.max(right - left, 1), (THUMB.height - 12) / Math.max(bottom - top, 1));
  return preview.points.map(([x, y]) => [
    THUMB.width / 2 + (x - (left + right) / 2) * scale,
    THUMB.height / 2 + (y - (top + bottom) / 2) * scale,
  ]);
}
