import { edgeEndpoints, edgeTransfer } from '../api/edges';
import type { GraphEdge, GraphResponse } from '../api/types';
import type { NodePosition } from '../graph/model';

export const MAX_STOPS = 50;

export type HopKind = 'forward' | 'against' | 'linked' | 'none';

export interface TrailHop {
  from: string;
  to: string;
  path: string[] | null;
  kind: HopKind;
}

export interface Trail {
  nodes: Set<string>;
  order: string[];
  links: Map<string, GraphEdge[]>;
  hops: TrailHop[];
}

const SENT = 1;
const GOT = 2;
const TOUCHED = 4;
const STEP = 60;

type Ties = Map<string, Map<string, number>>;

function tiesOf(response: GraphResponse): Ties {
  const ties: Ties = new Map();
  const tie = (a: string, b: string, bit: number) => {
    let near = ties.get(a);
    if (!near) {
      near = new Map();
      ties.set(a, near);
    }
    near.set(b, (near.get(b) ?? 0) | bit);
  };
  for (const edge of response.edges) {
    const ends = edge.succeeded ? edgeEndpoints(edge) : null;
    if (!ends) continue;
    const from = ends.from.toLowerCase();
    const to = ends.to.toLowerCase();
    if (from === to) continue;
    const money = edgeTransfer(edge) !== null;
    tie(from, to, money ? SENT : TOUCHED);
    tie(to, from, money ? GOT : TOUCHED);
  }
  return ties;
}

function shortest(ties: Ties, from: string, to: string, mask: number): string[] | null {
  const came = new Map<string, string>();
  const seen = new Set([from]);
  let front = [from];
  while (front.length > 0) {
    const next: string[] = [];
    for (const at of front) {
      for (const [near, bits] of ties.get(at) ?? []) {
        if ((bits & mask) === 0 || seen.has(near)) continue;
        seen.add(near);
        came.set(near, at);
        if (near === to) {
          const path = [to];
          for (let step = came.get(to); step !== undefined; step = came.get(step)) path.unshift(step);
          return path;
        }
        next.push(near);
      }
    }
    front = next;
  }
  return null;
}

const TIERS: Array<[number, HopKind]> = [[SENT, 'forward'], [SENT | GOT, 'against'], [SENT | GOT | TOUCHED, 'linked']];

export function findTrail(response: GraphResponse | null, stops: readonly string[]): Trail | null {
  if (stops.length === 0) return null;
  const ties = response && stops.length > 1 ? tiesOf(response) : new Map();
  const hops: TrailHop[] = [];
  const order: string[] = [stops[0]];
  const links = new Map<string, GraphEdge[]>();
  for (let index = 1; index < stops.length; index += 1) {
    const from = stops[index - 1];
    const to = stops[index];
    let found: TrailHop = { from, to, path: null, kind: 'none' };
    for (const [mask, kind] of TIERS) {
      const path = shortest(ties, from, to, mask);
      if (!path) continue;
      found = { from, to, path, kind };
      break;
    }
    hops.push(found);
    const path = found.path ?? [from, to];
    order.push(...path.slice(1));
    if (!found.path) continue;
    for (let step = 1; step < path.length; step += 1) {
      const a = path[step - 1];
      const b = path[step];
      const bits = ties.get(a)?.get(b) ?? 0;
      if ((bits & SENT) !== 0) links.set(`${a}>${b}`, []);
      else if ((bits & GOT) !== 0) links.set(`${b}>${a}`, []);
      else {
        links.set(`${a}>${b}`, []);
        links.set(`${b}>${a}`, []);
      }
    }
  }
  for (const edge of response && links.size > 0 ? response.edges : []) {
    const ends = edge.succeeded ? edgeEndpoints(edge) : null;
    if (ends) links.get(`${ends.from.toLowerCase()}>${ends.to.toLowerCase()}`)?.push(edge);
  }
  for (const [id, edges] of links) if (edges.length === 0) links.delete(id);
  return { nodes: new Set(order), order, links, hops };
}

export function placeTrail(known: Map<string, NodePosition> | undefined, order: readonly string[]): Map<string, NodePosition> | undefined {
  if (!known || order.every((id) => known.has(id))) return known;
  const out = new Map(known);
  const walk = (ids: readonly string[]) => {
    let at: NodePosition | undefined;
    ids.forEach((id, index) => {
      const own = out.get(id);
      if (own) at = own;
      else if (at) {
        at = { x: at.x + Math.cos(index * 0.7) * STEP, y: at.y + Math.sin(index * 0.7) * STEP, vx: 0, vy: 0 };
        out.set(id, at);
      }
    });
  };
  walk(order);
  walk([...order].reverse());
  return out;
}

export function trailMarks(trail: Trail, alias: (id: string) => string): { nodes: Set<string>; links: Set<string> } {
  const nodes = new Set<string>();
  const links = new Set<string>();
  for (const id of trail.nodes) nodes.add(id).add(alias(id));
  for (const id of trail.links.keys()) {
    const [from, to] = id.split('>');
    links.add(id);
    if (alias(from) !== alias(to)) links.add(`${alias(from)}>${alias(to)}`);
  }
  return { nodes, links };
}
