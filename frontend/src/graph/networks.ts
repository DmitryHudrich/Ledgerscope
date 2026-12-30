import { TRON_CHAINS, chainName } from '../lib/chain';
import { isBridgePlace, placeOf } from '../lib/place';
import type { GraphModel, GraphNode } from './model';

export interface NetworkZone {
  chain: number;
  name: string;
  color: string;
}

export interface Networks {
  of: ReadonlyMap<string, number>;
  zones: readonly NetworkZone[];
}

const COLORS: Record<number, string> = {
  1: '#627eea',
  10: '#ff7a45',
  56: '#e0a800',
  137: '#8247e5',
  8453: '#1fb6c9',
  42161: '#2d9cdb',
  43114: '#d6477a',
};

const TRON_COLOR = '#e5484d';
const COLUMN_WIDTH = 360;
const NODE_SPREAD = 90;
const COLUMN_GAP = 380;

export function networkColor(chain: number): string {
  if (TRON_CHAINS.has(chain)) return TRON_COLOR;
  return COLORS[chain] ?? `hsl(${(chain * 47) % 360} 62% 52%)`;
}

export function networksOf(model: GraphModel, home: number): Networks {
  const of = new Map<string, number>();
  const loose: GraphNode[] = [];
  for (const node of model.nodes) {
    if (isBridgePlace(node.id)) continue;
    if (node.id.startsWith('swap:') || node.id.startsWith('entity:')) loose.push(node);
    else of.set(node.id, placeOf(node.id).chain ?? home);
  }
  for (const node of loose) {
    const near = [...model.neighbors.get(node.id) ?? []].find((id) => of.has(id));
    of.set(node.id, near ? of.get(near)! : home);
  }
  const chains = [...new Set(of.values())].sort((a, b) => Number(b === home) - Number(a === home) || a - b);
  return {
    of,
    zones: chains.map((chain) => ({ chain, name: chainName(chain) ?? String(chain), color: networkColor(chain) })),
  };
}

export interface ZoneColumns {
  x: (node: GraphNode) => number;
  hold: () => void;
}

export function zoneColumns(model: GraphModel, networks: Networks): ZoneColumns {
  const counts = new Map<number, number>();
  for (const chain of networks.of.values()) counts.set(chain, (counts.get(chain) ?? 0) + 1);
  const widths = networks.zones.map((zone) => Math.max(COLUMN_WIDTH, NODE_SPREAD * Math.sqrt(counts.get(zone.chain) ?? 1)));
  const total = widths.reduce((sum, width) => sum + width, 0) + COLUMN_GAP * Math.max(widths.length - 1, 0);
  const columns = new Map<number, { center: number; half: number }>();
  let left = -total / 2;
  networks.zones.forEach((zone, index) => {
    columns.set(zone.chain, { center: left + widths[index] / 2, half: widths[index] / 2 });
    left += widths[index] + COLUMN_GAP;
  });
  const columnOf = (id: string) => {
    const chain = networks.of.get(id);
    return chain === undefined ? undefined : columns.get(chain);
  };
  return {
    x: (node) => {
      const own = columnOf(node.id);
      if (own) return own.center;
      const near = [...model.neighbors.get(node.id) ?? []].flatMap((id) => columnOf(id)?.center ?? []);
      return near.length === 0 ? 0 : near.reduce((sum, at) => sum + at, 0) / near.length;
    },
    hold: () => {
      for (const node of model.nodes) {
        if (isBridgePlace(node.id) && (node.fy === undefined || node.fy === null)) {
          const near = [...model.neighbors.get(node.id) ?? []].flatMap((id) => model.byId.get(id) ?? []);
          if (near.length > 0) {
            node.y += (near.reduce((sum, other) => sum + other.y, 0) / near.length - node.y) * 0.3;
            node.vy = 0;
          }
        }
        const column = columnOf(node.id);
        if (!column || (node.fx !== undefined && node.fx !== null)) continue;
        const next = Math.min(Math.max(node.x, column.center - column.half), column.center + column.half);
        if (next === node.x) continue;
        node.x = next;
        node.vx = 0;
      }
    },
  };
}
