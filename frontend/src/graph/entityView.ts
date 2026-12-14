import type { AssetFlow, GraphLink, GraphModel, GraphNode, LinkTone } from './model';

export const ENTITY_PREFIX = 'entity:';

export interface Owner {
  id: string;
  name: string;
}

export function entityNodeId(id: string): string {
  return `${ENTITY_PREFIX}${id}`;
}

export function isEntityNode(id: string): boolean {
  return id.startsWith(ENTITY_PREFIX);
}

export function entityIdOf(nodeId: string): string | null {
  return isEntityNode(nodeId) ? nodeId.slice(ENTITY_PREFIX.length) : null;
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
  if (a === 'call') return b;
  if (b === 'call') return a;
  return 'mixed';
}

export function collapseByEntity(model: GraphModel, owner: Map<string, Owner>, only = false): GraphModel {
  if (model.nodes.length === 0) return model;
  if (owner.size === 0 && !only) return model;

  const groups = new Map<string, { owner: Owner; members: GraphNode[] }>();
  for (const node of model.nodes) {
    const who = owner.get(node.id);
    if (!who) continue;
    const group = groups.get(who.id);
    if (group) group.members.push(node);
    else groups.set(who.id, { owner: who, members: [node] });
  }
  if (groups.size === 0 && !only) return model;

  const mapped = new Map<string, GraphNode>();
  const nodes: GraphNode[] = [];
  const supers = new Set<GraphNode>();
  for (const node of model.nodes) {
    if (owner.has(node.id) || only) continue;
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
    known.calls += link.calls;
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
    link.curve = (pairs.get(pair) ?? 1) > 1 ? (a < b ? 0.17 : -0.17) : 0;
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
