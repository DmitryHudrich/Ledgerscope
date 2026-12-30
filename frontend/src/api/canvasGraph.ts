import { joinPeers } from '../lib/crossChain';
import { rebaseTrace } from '../lib/rebaseTrace';
import { chainName, homeChain } from '../lib/chain';
import { splitRoots } from '../lib/networks';
import { placeOf, remotePlace } from '../lib/place';
import { RpcConfirmationRequired, call, failure, fetchGraph, fetchTaintPayload } from './client';
import type { GraphQuery, GraphResponse, GraphRoot, TraceQuery } from './types';

type Range = NonNullable<GraphQuery['ranges']>[number];

interface Aligned {
  from_block: number;
  to_block: number;
  from_time: number;
  to_time: number;
}

interface Span {
  from_block: number;
  to_block: number;
}

export interface CanvasGraph {
  graph: GraphResponse;
  failed: string[];
}

export class NetworkConfirmationRequired extends RpcConfirmationRequired {
  constructor(readonly chain: number, confirmation: RpcConfirmationRequired['confirmation']) {
    super(confirmation);
  }
}

async function align(home: number, chain: number, span: Span, signal?: AbortSignal): Promise<Aligned> {
  const params = new URLSearchParams({
    chain: String(home),
    to: String(chain),
    from_block: String(span.from_block),
    to_block: String(span.to_block),
  });
  const response = await call(`/coverage/aligned?${params}`, { method: 'GET' }, signal);
  if (!response.ok) throw await failure(response);
  return (await response.json()) as Aligned;
}

async function graphOn(query: GraphQuery, chain: number, confirmed: ReadonlySet<number>, signal?: AbortSignal): Promise<GraphResponse> {
  try {
    return await fetchGraph({ ...query, chain, confirm_rpc: confirmed.has(chain) }, signal);
  } catch (cause) {
    if (!(cause instanceof RpcConfirmationRequired)) throw cause;
    throw new NetworkConfirmationRequired(chain, cause.confirmation);
  }
}

function blockAt(spans: readonly Aligned[], home: readonly Span[], timestamp: number): number {
  let best = 0;
  let distance = Number.POSITIVE_INFINITY;
  spans.forEach((span, index) => {
    const away = Math.max(span.from_time - timestamp, timestamp - span.to_time, 0);
    if (away < distance) {
      best = index;
      distance = away;
    }
  });
  const span = spans[best];
  const own = home[best];
  const share = Math.min(Math.max((timestamp - span.from_time) / Math.max(span.to_time - span.from_time, 1), 0), 1);
  return Math.round(own.from_block + share * (own.to_block - own.from_block));
}

export async function fetchCanvasGraph(query: GraphQuery, confirmed: ReadonlySet<number>, signal?: AbortSignal): Promise<CanvasGraph> {
  const home = query.chain ?? homeChain() ?? 1;
  const roots = splitRoots(query.roots, home);
  if (query.scope === 'blocks' || roots.away.size === 0) {
    return { graph: await graphOn({ ...query, roots: roots.home }, home, confirmed, signal), failed: [] };
  }

  const spans: Span[] = query.ranges?.length ? query.ranges : [query];
  const base: GraphResponse = roots.home.length > 0
    ? await graphOn({ ...query, roots: roots.home }, home, confirmed, signal)
    : { nodes: [], edges: [], span: { from_block: query.from_block, to_block: query.to_block, block_count: query.to_block - query.from_block + 1 }, filled_from_rpc: [], truncated: false };

  const failed: string[] = [];
  const peers: Array<{ chain_id: number; graph: GraphResponse; roots: GraphRoot[] }> = [];
  let clock: Aligned[] | null = null;
  for (const [chain, own] of roots.away) {
    try {
      const aligned = await Promise.all(spans.map((span) => align(home, chain, span, signal)));
      const ranges: Range[] = aligned.map((span) => ({ from_block: span.from_block, to_block: span.to_block, source: 'auto', exact: false }));
      const graph = await graphOn({
        ...query,
        roots: own,
        ranges,
        from_block: Math.min(...ranges.map((range) => range.from_block)),
        to_block: Math.max(...ranges.map((range) => range.to_block)),
      }, chain, confirmed, signal);
      clock = aligned;
      peers.push({ chain_id: chain, graph, roots: own });
    } catch (cause) {
      if (signal?.aborted || cause instanceof RpcConfirmationRequired) throw cause;
      failed.push(`${chainName(chain) ?? chain}: ${cause instanceof Error ? cause.message : String(cause)}`);
    }
  }

  const known = clock;
  const joined = joinPeers({ ...base, peers }, home, known ? (timestamp) => blockAt(known, spans, timestamp) : undefined);
  const rooted = new Set(peers.flatMap((peer) => peer.roots.map((root) => remotePlace(peer.chain_id, root.address).toLowerCase())));
  return {
    graph: { ...joined, nodes: joined.nodes.map((node) => (rooted.has(node.address.toLowerCase()) ? { ...node, root: true, depth: 0 } : node)) },
    failed,
  };
}

export async function fetchCanvasTraces(query: TraceQuery, confirmed: ReadonlySet<number>, signal?: AbortSignal): Promise<GraphResponse[]> {
  const home = query.chain ?? homeChain() ?? 1;
  const seeds = new Map<number, string[]>();
  for (const seed of query.seeds) {
    const place = placeOf(seed);
    const chain = place.chain ?? home;
    seeds.set(chain, [...seeds.get(chain) ?? [], place.chain === null ? seed : place.address]);
  }

  const spans: Span[] = query.ranges?.length ? query.ranges : [query];
  const layers: GraphResponse[] = [];
  for (const [chain, own] of seeds) {
    const aligned = chain === home ? null : await Promise.all(spans.map((span) => align(home, chain, span, signal)));
    const ranges: Range[] | undefined = aligned?.map((span) => ({ from_block: span.from_block, to_block: span.to_block, source: 'auto', exact: false }));
    const asked: TraceQuery = ranges
      ? {
        ...query,
        chain,
        seeds: own,
        ranges,
        from_block: Math.min(...ranges.map((range) => range.from_block)),
        to_block: Math.max(...ranges.map((range) => range.to_block)),
      }
      : { ...query, chain, seeds: own };
    try {
      const payload = await fetchTaintPayload({ ...asked, confirm_rpc: confirmed.has(chain) }, signal);
      layers.push(joinPeers(rebaseTrace(payload, chain, home), home, aligned ? (timestamp) => blockAt(aligned, spans, timestamp) : undefined));
    } catch (cause) {
      if (!(cause instanceof RpcConfirmationRequired) || cause instanceof NetworkConfirmationRequired) throw cause;
      throw new NetworkConfirmationRequired(chain, cause.confirmation);
    }
  }
  return layers;
}
