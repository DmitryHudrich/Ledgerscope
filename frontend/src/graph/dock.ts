import type { GraphModel, GraphNode } from './model';

export interface Dock {
  home: GraphNode;
  swaps: GraphNode[];
}

interface Docks {
  byHome: Dock[];
  homeOf: Map<string, GraphNode>;
  links: Set<string>;
}

const HOME_GAP = 44;
const SIDE_GAP = 14;
const RING_GAP = 10;
const WIDE_CURVE = 0.32;
const TIGHT_CURVE = 0.18;
const ROOMY = 6;
const DIAMOND = 1.2;

const known = new WeakMap<GraphModel, Docks>();

export function docksOf(model: GraphModel): Docks {
  const cached = known.get(model);
  if (cached) return cached;
  const homeOf = new Map<string, GraphNode>();
  const links = new Set<string>();
  const byHome = new Map<string, Dock>();
  for (const node of model.nodes) {
    if (node.kind !== 'swap') continue;
    const near = model.linksByNode.get(node.id) ?? [];
    const paid = near.find((link) => link.target.id === node.id && link.source.kind !== 'swap');
    const back = paid && near.find((link) => link.source.id === node.id && link.target.id === paid.source.id);
    const home = paid && back ? model.byId.get(paid.source.id) : undefined;
    if (!paid || !back || !home) continue;
    homeOf.set(node.id, home);
    links.add(paid.id);
    links.add(back.id);
    const dock = byHome.get(home.id);
    if (dock) dock.swaps.push(node);
    else byHome.set(home.id, { home, swaps: [node] });
  }
  for (const dock of byHome.values()) {
    const curve = dock.swaps.length > ROOMY ? TIGHT_CURVE : WIDE_CURVE;
    for (const node of dock.swaps) {
      for (const link of model.linksByNode.get(node.id) ?? []) if (links.has(link.id)) link.curve = curve;
    }
    dock.swaps.sort((a, b) => a.firstSeen - b.firstSeen || a.firstBlock - b.firstBlock || (a.id < b.id ? -1 : 1));
  }
  const docks = { byHome: [...byHome.values()], homeOf, links };
  known.set(model, docks);
  return docks;
}

export interface Ring {
  radius: number;
  swaps: GraphNode[];
  step: number;
}

export function ringsOf(dock: Dock): Ring[] {
  const reach = Math.max(...dock.swaps.map((node) => node.r)) * DIAMOND;
  const rings: Ring[] = [];
  let radius = dock.home.r + HOME_GAP + reach;
  for (let placed = 0; placed < dock.swaps.length; radius += reach * 2 + RING_GAP) {
    const step = 2 * Math.asin(Math.min(1, (reach * 2 + SIDE_GAP) / (2 * radius)));
    const room = Math.max(1, Math.floor((Math.PI * 2) / step));
    const swaps = dock.swaps.slice(placed, placed + room);
    rings.push({ radius, swaps, step });
    placed += swaps.length;
  }
  return rings;
}

export function dockReach(dock: Dock): number {
  const rings = ringsOf(dock);
  const last = rings[rings.length - 1];
  return last.radius + Math.max(...last.swaps.map((node) => node.r)) * DIAMOND;
}

export function placeDocked(model: GraphModel): void {
  for (const dock of docksOf(model).byHome) {
    ringsOf(dock).forEach((ring, depth) => {
      ring.swaps.forEach((node, index) => {
        const angle = -Math.PI / 2 + (index - (ring.swaps.length - 1) / 2 + (depth % 2) / 2) * ring.step;
        node.x = dock.home.x + Math.cos(angle) * ring.radius;
        node.y = dock.home.y + Math.sin(angle) * ring.radius;
        node.vx = 0;
        node.vy = 0;
      });
    });
  }
}
