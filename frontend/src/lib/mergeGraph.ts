import { edgeEndpoints, edgeTransfer } from '../api/edges';
import type { GraphEdge, GraphNode, GraphResponse, GraphTag } from '../api/types';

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
      if (!labels.some((other) => other.value === label.value && other.source === label.source)) labels.push(label);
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
    truncated: base.truncated || layer.truncated,
    taint: layer.taint,
  };
}

export function withoutTaint(graph: GraphResponse): GraphResponse {
  if (!graph.taint) return graph;
  const { taint: _dropped, ...rest } = graph;
  return rest;
}
