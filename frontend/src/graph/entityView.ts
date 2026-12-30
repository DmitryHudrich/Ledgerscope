import { isBridgePlace, isRemotePlace } from '../lib/place';
import { isSwapNode } from '../lib/swapNodes';
import { QUIET_TONES, isQuiet, type AssetFlow, type GraphLink, type GraphModel, type GraphNode, type LinkTone } from './model';

export const ENTITY_PREFIX = 'entity:';

export interface Owner {
  id: string;
  name: string;
}

export function entityNodeId(id: string): string {
  return `${ENTITY_PREFIX}${id}`;
}

export function isAddressNode(id: string): boolean {
  return !isEntityNode(id) && !isSwapNode(id) && !isRemotePlace(id) && !isBridgePlace(id);
}

export function isEntityNode(id: string): boolean {
  return id.startsWith(ENTITY_PREFIX);
}

export function entityIdOf(nodeId: string): string | null {
  return isEntityNode(nodeId) ? nodeId.slice(ENTITY_PREFIX.length) : null;
}

const PEEK_LIMIT = 150;
const PEEK_RING = 24;
const PEEK_REACH = 90;

export function peekedIds(model: GraphModel, focus: string): string[] {
  return model.byId.has(focus) ? [focus, ...[...(model.neighbors.get(focus) ?? [])].slice(0, PEEK_LIMIT)] : [];
}

export function ringAround(known: ReadonlyMap<string, GraphNode>, members: GraphModel, focus: string, around: ReadonlySet<string>): ReadonlyMap<string, GraphNode> {
  const centre = known.get(focus);
  const added = members.nodes.filter((node) => around.has(node.id) && !known.has(node.id));
  if (!centre || added.length === 0) return known;
  const out = new Map(known);
  let placed = 0;
  for (let ring = 0; placed < added.length; ring += 1) {
    const radius = 80 + ring * 46;
    const room = Math.min(Math.floor((Math.PI * 2 * radius) / PEEK_RING), added.length - placed);
    for (let index = 0; index < room; index += 1) {
      const angle = ((index + (ring % 2) / 2) / room) * Math.PI * 2 - Math.PI / 2;
      const node = added[placed + index];
      out.set(node.id, { ...node, x: centre.x + Math.cos(angle) * radius, y: centre.y + Math.sin(angle) * radius, fx: null, fy: null });
    }
    placed += room;
  }
  return out;
}

export function graftAround(known: ReadonlyMap<string, GraphNode>, members: GraphModel): ReadonlyMap<string, GraphNode> {
  const out = new Map(known);
  const shifts = new Map<string, { dx: number; dy: number }>();
  let dx = 0;
  let dy = 0;
  for (const node of members.nodes) {
    const at = known.get(node.id);
    if (!at) continue;
    const shift = { dx: at.x - node.x, dy: at.y - node.y };
    shifts.set(node.id, shift);
    dx += shift.dx;
    dy += shift.dy;
  }
  if (shifts.size === 0) return known;
  const mean = { dx: dx / shifts.size, dy: dy / shifts.size };
  const queue = [...shifts.keys()];
  for (let index = 0; index < queue.length; index += 1) {
    const shift = shifts.get(queue[index]) ?? mean;
    for (const near of members.neighbors.get(queue[index]) ?? []) {
      if (shifts.has(near)) continue;
      shifts.set(near, shift);
      queue.push(near);
    }
  }
  for (const node of members.nodes) {
    if (known.has(node.id)) continue;
    const shift = shifts.get(node.id) ?? mean;
    out.set(node.id, { ...node, x: node.x + shift.dx, y: node.y + shift.dy, fx: null, fy: null });
  }
  return out;
}

export function routeTo(model: GraphModel, target: string, starts: Iterable<string>): string[] | null {
  if (!model.byId.has(target)) return null;
  const goals = new Set([...starts].filter((id) => model.byId.has(id)));
  if (goals.has(target)) return [target];
  const next = new Map<string, string | null>([[target, null]]);
  const queue = [target];
  for (let index = 0; index < queue.length; index += 1) {
    const id = queue[index];
    for (const near of model.neighbors.get(id) ?? []) {
      if (next.has(near)) continue;
      next.set(near, id);
      if (goals.has(near)) {
        const route: string[] = [];
        for (let step: string | null = near; step !== null; step = next.get(step) ?? null) route.push(step);
        return route;
      }
      queue.push(near);
    }
  }
  return null;
}

const ROUTE_STEP = 130;
const ROUTE_ANGLES = 24;

export function placeRoute(known: ReadonlyMap<string, GraphNode>, members: GraphModel, route: readonly string[]): ReadonlyMap<string, GraphNode> {
  if (!route.some((id) => !known.has(id))) return known;
  const out = new Map(known);
  const taken = members.nodes.flatMap((node) => known.get(node.id) ?? []);
  for (let index = 1; index < route.length; index += 1) {
    const from = out.get(route[index - 1]);
    const node = members.byId.get(route[index]);
    if (!from || !node || out.has(node.id)) continue;
    let best = { x: from.x + ROUTE_STEP, y: from.y };
    let room = -1;
    for (let turn = 0; turn < ROUTE_ANGLES; turn += 1) {
      const angle = (turn / ROUTE_ANGLES) * Math.PI * 2;
      const x = from.x + Math.cos(angle) * ROUTE_STEP;
      const y = from.y + Math.sin(angle) * ROUTE_STEP;
      let clear = Infinity;
      for (const other of taken) if (other.id !== from.id) clear = Math.min(clear, Math.hypot(other.x - x, other.y - y));
      if (clear > room) {
        room = clear;
        best = { x, y };
      }
    }
    const placed = { ...node, ...best, fx: null, fy: null };
    out.set(node.id, placed);
    taken.push(placed);
  }
  return out;
}

export function strayed(known: ReadonlyMap<string, GraphNode>, model: GraphModel, focus: string, at: { x: number; y: number }, zoom: number): boolean {
  const from = known.get(focus);
  if (!from) return true;
  const reach = PEEK_REACH / zoom;
  return [focus, ...(model.neighbors.get(focus) ?? [])].every((id) => {
    const to = known.get(id);
    if (!to) return true;
    const dx = to.x - from.x;
    const dy = to.y - from.y;
    const length = dx * dx + dy * dy;
    const along = length === 0 ? 0 : Math.max(0, Math.min(1, ((at.x - from.x) * dx + (at.y - from.y) * dy) / length));
    return Math.hypot(at.x - from.x - dx * along, at.y - from.y - dy * along) > reach;
  });
}

function mergeFlows(into: Map<string, AssetFlow>, flows: Iterable<AssetFlow>): void {
  for (const flow of flows) {
    const known = into.get(flow.key);
    if (known) {
      known.amount += flow.amount;
      known.count += flow.count;
    } else {
      into.set(flow.key, { ...flow });
    }
  }
}

function mergeAmounts(into: Map<string, bigint>, from: Map<string, bigint>): void {
  for (const [key, amount] of from) into.set(key, (into.get(key) ?? 0n) + amount);
}

function superNode(owner: Owner, members: GraphNode[]): GraphNode {
  const first = members[0];
  let x = 0;
  let y = 0;
  let placed = 0;
  for (const member of members) {
    if (Number.isFinite(member.x) && Number.isFinite(member.y)) {
      x += member.x;
      y += member.y;
      placed += 1;
    }
  }
  const taintIn = new Map<string, bigint>();
  const taintHeld = new Map<string, bigint>();
  const taintFunded = new Map<string, bigint>();
  for (const member of members) {
    mergeAmounts(taintIn, member.taintIn);
    mergeAmounts(taintHeld, member.taintHeld);
    mergeAmounts(taintFunded, member.taintFunded);
  }
  const steps = members.map((member) => member.taintStep).filter((step): step is number => step !== null);
  const seen = members.map((member) => member.firstSeen).filter((stamp) => stamp > 0);
  const blocks = members.map((member) => member.firstBlock).filter((block) => block > 0);
  return {
    id: entityNodeId(owner.id),
    systemLabels: [{ value: owner.name, source: 'entity' }],
    kind: members.every((member) => member.kind === 'contract') ? 'contract' : 'eoa',
    root: members.some((member) => member.root),
    tags: members.flatMap((member) => member.tags),
    depth: Math.min(...members.map((member) => member.depth)),
    expanded: members.some((member) => member.expanded),
    inCount: 0,
    outCount: 0,
    valueIn: 0n,
    valueOut: 0n,
    assetsIn: new Map(),
    assetsOut: new Map(),
    turnover: 0,
    taint: members.find((member) => member.taint === 'seed')?.taint
      ?? members.find((member) => member.taint !== null)?.taint
      ?? null,
    taintStep: steps.length > 0 ? steps.reduce((best, step) => (Math.abs(step) < Math.abs(best) ? step : best)) : null,
    taintIn,
    taintHeld,
    taintFunded,
    degree: 0,
    firstBlock: blocks.length > 0 ? Math.min(...blocks) : 0,
    lastBlock: Math.max(...members.map((member) => member.lastBlock)),
    firstSeen: seen.length > 0 ? Math.min(...seen) : 0,
    lastSeen: Math.max(...members.map((member) => member.lastSeen)),
    r: Math.min(5 + 4.5 * Math.sqrt(members.length) + (first.root ? 3 : 0), 30),
    x: placed > 0 ? x / placed : Number.NaN,
    y: placed > 0 ? y / placed : Number.NaN,
    vx: 0,
    vy: 0,
  };
}

function toneOf(a: LinkTone, b: LinkTone): LinkTone {
  if (a === b) return a;
  if (a === 'swap' || b === 'swap') return 'swap';
  if (isQuiet(a) && isQuiet(b)) return QUIET_TONES.find((tone) => tone === a || tone === b) ?? a;
  if (isQuiet(a)) return b;
  if (isQuiet(b)) return a;
  return 'mixed';
}

export function collapseByEntity(model: GraphModel, owner: Map<string, Owner>): GraphModel {
  if (model.nodes.length === 0 || owner.size === 0) return model;

  const groups = new Map<string, { owner: Owner; members: GraphNode[] }>();
  for (const node of model.nodes) {
    const who = owner.get(node.id);
    if (!who) continue;
    const group = groups.get(who.id);
    if (group) group.members.push(node);
    else groups.set(who.id, { owner: who, members: [node] });
  }
  if (groups.size === 0) return model;

  const mapped = new Map<string, GraphNode>();
  const nodes: GraphNode[] = [];
  const supers = new Set<GraphNode>();
  for (const node of model.nodes) {
    if (owner.has(node.id)) continue;
    const copy: GraphNode = {
      ...node,
      inCount: 0,
      outCount: 0,
      valueIn: 0n,
      valueOut: 0n,
      assetsIn: new Map(),
      assetsOut: new Map(),
      degree: 0,
    };
    mapped.set(node.id, copy);
    nodes.push(copy);
  }
  for (const { owner: who, members } of groups.values()) {
    const node = superNode(who, members);
    supers.add(node);
    nodes.push(node);
    for (const member of members) mapped.set(member.id, node);
  }

  const bundles = new Map<string, GraphLink>();
  for (const link of model.links) {
    const source = mapped.get(link.source.id);
    const target = mapped.get(link.target.id);
    if (!source || !target) continue;
    const id = `${source.id}>${target.id}`;
    const known = bundles.get(id);
    if (!known) {
      bundles.set(id, {
        ...link,
        id,
        source,
        target,
        txs: [...link.txs],
        tags: [...link.tags],
        quiet: { ...link.quiet },
        assets: link.assets.map((flow) => ({ ...flow })),
        selfLoop: source === target,
        curve: 0,
      });
      continue;
    }
    known.txs.push(...link.txs);
    known.tags.push(...link.tags);
    known.count += link.count;
    known.value += link.value;
    const flows = new Map(known.assets.map((flow) => [flow.key, flow] as const));
    mergeFlows(flows, link.assets);
    known.assets = [...flows.values()];
    known.weight += link.weight;
    known.taint = Math.max(known.taint, link.taint);
    known.transfers += link.transfers;
    known.swaps += link.swaps;
    for (const tone of QUIET_TONES) known.quiet[tone] += link.quiet[tone];
    known.failed += link.failed;
    known.tone = toneOf(known.tone, link.tone);
    known.width = Math.min(Math.max(known.width, link.width) + 0.5, 6);
  }
  const links = [...bundles.values()];

  const byId = new Map(nodes.map((node) => [node.id, node] as const));
  const linksByNode = new Map<string, GraphLink[]>();
  const neighbors = new Map<string, Set<string>>();
  const pairs = new Map<string, number>();
  for (const link of links) {
    const { source, target } = link;
    source.outCount += link.count;
    source.valueOut += link.value;
    target.inCount += link.count;
    target.valueIn += link.value;
    mergeFlows(source.assetsOut, link.assets);
    mergeFlows(target.assetsIn, link.assets);
    for (const id of new Set([source.id, target.id])) {
      const list = linksByNode.get(id);
      if (list) list.push(link);
      else linksByNode.set(id, [link]);
    }
    if (!neighbors.has(source.id)) neighbors.set(source.id, new Set());
    if (!neighbors.has(target.id)) neighbors.set(target.id, new Set());
    neighbors.get(source.id)?.add(target.id);
    neighbors.get(target.id)?.add(source.id);
    const pair = source.id < target.id ? `${source.id}|${target.id}` : `${target.id}|${source.id}`;
    pairs.set(pair, (pairs.get(pair) ?? 0) + 1);
  }
  for (const link of links) {
    if (link.selfLoop) continue;
    const a = link.source.id;
    const b = link.target.id;
    const pair = a < b ? `${a}|${b}` : `${b}|${a}`;
    link.curve = (pairs.get(pair) ?? 1) > 1 ? 0.17 : 0;
  }
  for (const node of nodes) node.degree = neighbors.get(node.id)?.size ?? 0;

  return {
    ...model,
    nodes,
    links,
    byId,
    linksByNode,
    neighbors,
    stats: {
      ...model.stats,
      nodes: nodes.length,
      links: links.length,
      txs: links.reduce((sum, link) => sum + link.count, 0),
    },
  };
}
