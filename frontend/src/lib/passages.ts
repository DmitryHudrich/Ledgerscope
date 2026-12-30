import { edgeEndpoints, edgeTransfer } from '../api/edges';
import type { CrossingLink, CrossingSide, GraphEdge, GraphNode, GraphResponse, GraphTag } from '../api/types';
import { call, failure } from '../api/client';
import { chainName, nativeOf, parseAddressInput } from './chain';
import { crossingTitle, nearestBlock, tokensOf } from './crossChain';
import { formatAmount, parseWei, shortAddress } from './format';
import { placeOf, remotePlace } from './place';

const ZERO = '0x0000000000000000000000000000000000000000';
const MAX_TOUCHES = 5000;
const ADDRESS_RE = /^(0x[0-9a-fA-F]{40}|T[1-9A-HJ-NP-Za-km-z]{33})$/;

interface Party {
  chain_id: number;
  address: string;
}

export interface Passage {
  link: CrossingLink;
  from: Party | null;
  to: Party | null;
}

export interface PassageSummary {
  id: string;
  title: string;
  linked: boolean;
  status: CrossingLink['status'];
  amount: string;
  node: string;
  from: string | null;
  to: string | null;
}

function touchesOf(graph: GraphResponse, home: number) {
  const out = new Map<number, Map<string, { tx_hash: string; from: string; to: string }>>();
  for (const edge of graph.edges) {
    if (!edge.succeeded || edge.kind === 'crossing' || edgeTransfer(edge) === null) continue;
    const ends = edgeEndpoints(edge);
    if (!ends) continue;
    const from = placeOf(ends.from).address;
    const to = placeOf(ends.to).address;
    if (!ADDRESS_RE.test(from) || !ADDRESS_RE.test(to)) continue;
    const chain = edge.chain_id ?? home;
    const own = out.get(chain) ?? new Map<string, { tx_hash: string; from: string; to: string }>();
    if (own.size < MAX_TOUCHES) own.set([edge.tx_hash, from, to].join('|'), { tx_hash: edge.tx_hash, from, to });
    out.set(chain, own);
  }
  return out;
}

export async function fetchPassages(graph: GraphResponse, home: number, signal?: AbortSignal): Promise<Passage[]> {
  const found = await Promise.all([...touchesOf(graph, home)].map(async ([chain, touches]) => {
    const response = await call('/graph/crossings', {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ chain, transfers: [...touches.values()] }),
    }, signal);
    if (!response.ok) throw await failure(response);
    return (await response.json()) as Passage[];
  }));
  return found.flat();
}

function placed(party: Party, home: number): string {
  return party.chain_id === home ? party.address : remotePlace(party.chain_id, party.address);
}

export function passageLayer(graph: GraphResponse, passages: readonly Passage[], home: number): GraphResponse | null {
  if (passages.length === 0) return null;
  const tokens = tokensOf(graph.edges);
  const near = nearestBlock(graph.edges.filter((edge) => edge.chain_id === undefined), () => graph.span.from_block);
  const known = new Set(graph.nodes.map((node) => node.address.toLowerCase()));
  const nodes: GraphNode[] = [];
  const edges: GraphEdge[] = [];
  const tags: GraphTag[] = [];
  const links: CrossingLink[] = [];
  const seen = new Set<string>();

  const need = (address: string, labels: GraphNode['labels'] = []) => {
    if (known.has(address.toLowerCase())) return false;
    known.add(address.toLowerCase());
    nodes.push({ address, labels, depth: 1, root: false, expanded: false });
    return true;
  };

  const paid = (side: CrossingSide, from: string, token: string | null): string | null => {
    const fitting = graph.edges.filter((edge) => {
      if (edge.kind === 'crossing' || !edge.succeeded || edge.tx_hash !== side.tx_hash) return false;
      const transfer = edgeTransfer(edge);
      if (!transfer || edgeEndpoints(edge)?.from.toLowerCase() !== from.toLowerCase()) return false;
      const same = token === null ? transfer.native : transfer.key.toLowerCase() === token.toLowerCase();
      return same && transfer.amount >= parseWei(side.amount ?? '0');
    });
    return fitting.length === 1 ? edgeTransfer(fitting[0])?.amount.toString() ?? null : null;
  };

  const leg = (link: CrossingLink, side: CrossingSide, from: string, to: string) => {
    if (side.amount === null) return;
    const key = [side.tx_hash, from, to, side.amount].join('|').toLowerCase();
    if (seen.has(key)) return;
    seen.add(key);
    const chain = side.chain_id;
    const asset = side.token === null ? ZERO : (parseAddressInput(side.token) ?? side.token).toLowerCase();
    const native = asset === ZERO;
    const token = chain === home
      ? native ? null : asset
      : remotePlace(chain, native ? 'native' : asset);
    const info = token === null || native ? nativeOf(chain) : tokens.get(token.toLowerCase());
    const amount = to === link.node ? paid(side, from, token) ?? side.amount : side.amount;
    edges.push({
      kind: 'crossing',
      tx_hash: side.tx_hash,
      block_number: near(side.timestamp),
      timestamp: side.timestamp,
      succeeded: true,
      ...(chain === home ? {} : { chain_id: chain }),
      from,
      to,
      token,
      amount,
      symbol: info?.symbol ?? '',
      decimals: info?.decimals ?? null,
      crossing: link,
    });
    need(from);
    need(to);
  };

  for (const { link, from, to } of passages) {
    const departure = link.side === 'departure' ? link.near : link.far;
    const arrival = link.side === 'arrival' ? link.near : link.far;
    if ((!from || !departure) && (!to || !arrival)) continue;
    links.push(link);
    if (need(link.node, [{ value: crossingTitle(link), source: link.source.name }])) {
      tags.push({
        subject_kind: 'address',
        subject: link.node,
        key: 'entity.bridge',
        category: 'entity',
        confidence: 1,
        source: link.source,
        evidence: [link.near.tx_hash, ...(link.far ? [link.far.tx_hash] : [])],
        note: `${link.name}: ${link.id}`,
      });
    }
    if (from && departure) leg(link, departure, placed(from, home), link.node);
    if (to && arrival) leg(link, arrival, link.node, placed(to, home));
  }
  if (edges.length === 0) return null;
  return { ...graph, nodes, edges, tags, swaps: [], crossings: links, taint: undefined, truncated: false, inner_unknown: 0 };
}

export function summarize(layer: GraphResponse | null, passages: readonly Passage[], home: number): PassageSummary[] {
  const seen = new Set<string>();
  const out: PassageSummary[] = [];
  for (const { link, from, to } of passages) {
    const id = `${link.node}`.toLowerCase();
    if (seen.has(id) || !layer?.crossings?.some((item) => item.node.toLowerCase() === id)) continue;
    seen.add(id);
    const edge = layer.edges.find((item) => item.kind === 'crossing' && item.crossing.node.toLowerCase() === id);
    const source = link.side === 'departure' ? link.near : link.far;
    const target = link.side === 'arrival' ? link.near : link.far;
    const route = [source?.chain_id, target?.chain_id ?? link.network_chain].map((chain) => (chain ? chainName(chain) ?? String(chain) : link.network ?? '?'));
    out.push({
      id,
      title: `${route[0]} → ${route[1]} · ${link.name}`,
      linked: link.status === 'linked',
      status: link.status,
      amount: edge?.kind === 'crossing' ? formatAmount(parseWei(edge.amount), edge.decimals, edge.symbol) : '',
      node: link.node,
      from: from ? placed(from, home) : null,
      to: to ? placed(to, home) : null,
    });
  }
  return out;
}

export function touchKey(graph: GraphResponse | null): string {
  if (!graph) return '';
  return [...new Set(graph.edges.filter((edge) => edge.kind !== 'crossing').map((edge) => edge.tx_hash))].join('|');
}

export function partyName(id: string): string {
  return shortAddress(placeOf(id).address);
}
