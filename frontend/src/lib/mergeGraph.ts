import { edgeEndpoints, edgeTransfer } from '../api/edges';
import type { GraphEdge, GraphNode, GraphResponse, GraphTag, TaintInfo } from '../api/types';

function edgeKey(edge: GraphEdge): string {
  const ends = edgeEndpoints(edge);
  const transfer = edgeTransfer(edge);
  return [
    edge.tx_hash.toLowerCase(),
    edge.kind,
    ends?.from.toLowerCase() ?? '',
    ends?.to.toLowerCase() ?? '',
    transfer?.key ?? '',
    transfer?.amount.toString() ?? '',
    edge.kind === 'contract_interaction' && edge.action.kind === 'approval' ? `approval:${edge.action.token.toLowerCase()}` : '',
    edge.kind === 'contract_interaction' && (edge.action.kind === 'wrap' || edge.action.kind === 'unwrap') ? `${edge.action.kind}:${edge.action.amount}` : '',
  ].join('|');
}

function tagKey(tag: GraphTag): string {
  return `${tag.subject_kind}|${tag.subject.toLowerCase()}|${tag.key}|${tag.source.name}`;
}

export function mergeGraphs(base: GraphResponse | null, layer: GraphResponse | null): GraphResponse | null {
  if (!layer) return base;
  if (!base) return layer;

  const nodes = new Map<string, GraphNode>();
  for (const node of base.nodes) nodes.set(node.address.toLowerCase(), node);
  for (const node of layer.nodes) {
    const id = node.address.toLowerCase();
    const known = nodes.get(id);
    if (!known) {
      nodes.set(id, { ...node, root: false });
      continue;
    }
    const labels = [...known.labels];
    for (const label of node.labels) {
      const at = labels.findIndex((other) => other.value === label.value && other.source === label.source);
      if (at < 0) labels.push(label);
      else labels[at] = label;
    }
    nodes.set(id, { ...known, labels, depth: Math.min(known.depth, node.depth) });
  }

  const seen = new Set(base.edges.map(edgeKey));
  const edges = [...base.edges];
  for (const edge of layer.edges) {
    const key = edgeKey(edge);
    if (seen.has(key)) continue;
    seen.add(key);
    edges.push(edge);
  }

  const tagSeen = new Set((base.tags ?? []).map(tagKey));
  const tags = [...(base.tags ?? [])];
  for (const tag of layer.tags ?? []) {
    const key = tagKey(tag);
    if (tagSeen.has(key)) continue;
    tagSeen.add(key);
    tags.push(tag);
  }

  return {
    ...base,
    nodes: [...nodes.values()],
    edges,
    tags,
    swaps: union(base.swaps ?? [], layer.swaps ?? [], (swap) => swap.tx_hash),
    truncated: base.truncated || layer.truncated,
    inner_unknown: Math.max(base.inner_unknown ?? 0, layer.inner_unknown ?? 0),
    taint: layer.taint,
    crossings: union(base.crossings ?? [], layer.crossings ?? [], (link) => `${link.node}|${link.side}`),
  };
}

function union<T>(previous: T[], next: T[], key: (item: T) => string): T[] {
  const out = new Map<string, T>();
  for (const item of previous) out.set(key(item).toLowerCase(), item);
  for (const item of next) out.set(key(item).toLowerCase(), item);
  return [...out.values()];
}

function mergeTaint(previous: TaintInfo, next: TaintInfo): TaintInfo {
  const text = (value: string) => value;
  return {
    ...next,
    direction: (previous.direction ?? 'forward') === (next.direction ?? 'forward') ? next.direction : 'both',
    seeds: union(previous.seeds, next.seeds, text),
    sinks: union(previous.sinks, next.sinks, text),
    transit: union(previous.transit, next.transit, text),
    flows: union(previous.flows, next.flows, (flow) => [flow.tx_hash, flow.kind, flow.from, flow.to, flow.asset.kind, flow.asset.id, flow.amount, flow.direction ?? 'forward'].join('|')),
    holdings: union(previous.holdings, next.holdings, (holding) => [holding.address, holding.asset.kind, holding.asset.id].join('|')),
    origins: union(previous.origins ?? [], next.origins ?? [], (origin) => [origin.address, origin.asset.kind, origin.asset.id, origin.upstream].join('|')),
    received: union(previous.received ?? [], next.received ?? [], (received) => [received.asset.kind, received.asset.id].join('|')),
  };
}

export function mergeTraces(previous: GraphResponse | null, next: GraphResponse): GraphResponse {
  const merged = mergeGraphs(previous, next) ?? next;
  if (!previous?.taint || !next.taint) return { ...merged, taint: next.taint ?? previous?.taint };
  return { ...merged, taint: mergeTaint(previous.taint, next.taint) };
}

export function withoutTaint(graph: GraphResponse): GraphResponse {
  if (!graph.taint) return graph;
  const { taint: _dropped, crossings: _links, ...rest } = graph;
  return rest;
}
