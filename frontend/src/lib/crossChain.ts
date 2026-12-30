import { edgeEndpoints, edgeTransfer } from '../api/edges';
import type {
  ContractAction, CrossingLink, GraphEdge, GraphNode, GraphResponse, GraphTag, SettledSwap, SwapParty, TaintAsset, TaintFlow, TaintInfo,
} from '../api/types';
import { TRON_CHAINS, chainName, homeChain, nativeOf } from './chain';
import { formatAmount, parseWei } from './format';
import { BRIDGE_PREFIX, isBridgePlace, remotePlace } from './place';

const ZERO = '0x0000000000000000000000000000000000000000';
const TWIN_SOURCE = 'same address';

export interface TracePayload extends GraphResponse {
  peers?: Array<{ chain_id: number; graph: GraphResponse }>;
}

interface TokenInfo {
  symbol: string;
  decimals: number | null;
}

function moveAction(action: ContractAction, at: (address: string) => string, token: (address: string) => string, native: TokenInfo): ContractAction {
  switch (action.kind) {
    case 'erc20_transfer':
      return { ...action, token: token(action.token), from: at(action.from), to: at(action.to) };
    case 'approval':
      return { ...action, token: token(action.token), owner: at(action.owner), spender: at(action.spender) };
    case 'wrap':
    case 'unwrap':
      return { ...action, token: token(action.token), holder: at(action.holder) };
    case 'swap':
      return {
        ...action,
        pool: at(action.pool),
        token_in: token(action.token_in),
        token_out: token(action.token_out),
        ...(action.token_in.toLowerCase() === ZERO ? { symbol_in: native.symbol, decimals_in: native.decimals } : {}),
        ...(action.token_out.toLowerCase() === ZERO ? { symbol_out: native.symbol, decimals_out: native.decimals } : {}),
      };
    case 'other':
      return action;
  }
}

function moveEdge(edge: GraphEdge, chain: number, near: (timestamp: number) => number): GraphEdge {
  const at = (address: string) => remotePlace(chain, address);
  const token = (address: string) => remotePlace(chain, address.toLowerCase() === ZERO ? 'native' : address);
  const meta = { chain_id: chain, chain_block: edge.block_number, block_number: near(edge.timestamp) };
  switch (edge.kind) {
    case 'native_transfer':
    case 'asset_transfer':
      return { ...edge, ...meta, from: at(edge.from), to: at(edge.to) };
    case 'system_action':
      return { ...edge, ...meta, from: at(edge.from), to: edge.to ? at(edge.to) : null };
    case 'contract_deployment':
      return { ...edge, ...meta, deployer: at(edge.deployer), contract_address: at(edge.contract_address) };
    case 'contract_interaction':
      return {
        ...edge,
        ...meta,
        interactor: at(edge.interactor),
        contract_address: at(edge.contract_address),
        action: moveAction(edge.action, at, token, nativeOf(chain)),
      };
    default:
      return { ...edge, ...meta };
  }
}

function moveSwap(swap: SettledSwap, chain: number, near: (timestamp: number) => number): SettledSwap {
  const native = nativeOf(chain);
  const party = (item: SwapParty): SwapParty => ({ ...item, address: remotePlace(chain, item.address) });
  const token = (address: string) => remotePlace(chain, address.toLowerCase() === ZERO ? 'native' : address);
  const isNative = (address: string) => address.toLowerCase() === ZERO;
  return {
    ...swap,
    block_number: near(swap.timestamp),
    payer: party(swap.payer),
    token_in: token(swap.token_in),
    token_out: token(swap.token_out),
    ...(isNative(swap.token_in) ? { symbol_in: native.symbol, decimals_in: native.decimals } : {}),
    ...(isNative(swap.token_out) ? { symbol_out: native.symbol, decimals_out: native.decimals } : {}),
    received: swap.received.map((item) => ({ ...item, recipient: party(item.recipient) })),
    extras: swap.extras?.map((item) => ({
      ...item,
      recipient: party(item.recipient),
      token: token(item.token),
      ...(isNative(item.token) ? { symbol: native.symbol, decimals: native.decimals } : {}),
    })),
  };
}

function moveAsset(asset: TaintAsset, home: number): TaintAsset {
  const chain = asset.chain_id ?? home;
  if (chain === home) return asset;
  return { ...asset, kind: asset.kind === 'issued' ? 'issued' : 'token', id: remotePlace(chain, asset.id ?? 'native') };
}

function moveTaint(taint: TaintInfo, home: number, near: (timestamp: number) => number): TaintInfo {
  const asset = <T extends { asset: TaintAsset }>(item: T): T => ({ ...item, asset: moveAsset(item.asset, home) });
  return {
    ...taint,
    flows: taint.flows.map((flow) => ({
      ...asset(flow),
      ...((flow.chain_id ?? home) === home ? {} : { block_number: near(flow.timestamp) }),
    })),
    holdings: taint.holdings.map(asset),
    origins: taint.origins?.map(asset),
    received: taint.received?.map(asset),
    risk: taint.risk && {
      ...taint.risk,
      exposures: taint.risk.exposures.map(asset),
      compared: taint.risk.compared.map(asset),
      verdicts: taint.risk.verdicts.map(asset),
    },
  };
}

export function nearestBlock(edges: readonly GraphEdge[], fallback: (timestamp: number) => number): (timestamp: number) => number {
  const known = edges
    .filter((edge) => edge.timestamp > 0)
    .map((edge) => ({ time: edge.timestamp, block: edge.block_number }))
    .sort((left, right) => left.time - right.time);
  return (timestamp) => {
    let best = known[0];
    if (!best) return fallback(timestamp);
    for (const item of known) {
      if (Math.abs(item.time - timestamp) < Math.abs(best.time - timestamp)) best = item;
      if (item.time > timestamp) break;
    }
    return best.block;
  };
}

export function tokensOf(edges: readonly GraphEdge[]): Map<string, TokenInfo> {
  const found = new Map<string, TokenInfo>();
  for (const edge of edges) {
    if (edge.kind === 'contract_interaction' && edge.action.kind === 'erc20_transfer') {
      found.set(edge.action.token.toLowerCase(), { symbol: edge.action.token_name, decimals: edge.action.decimals });
    }
    if (edge.kind === 'asset_transfer') found.set(edge.asset_id.toLowerCase(), { symbol: edge.symbol, decimals: edge.decimals });
  }
  return found;
}

export function crossingNetwork(link: CrossingLink): string | null {
  return link.network_chain !== null ? chainName(link.network_chain) ?? link.network : link.network;
}

export function crossingTitle(link: CrossingLink): string {
  const network = crossingNetwork(link) ?? '?';
  return link.side === 'departure' ? `${link.name} → ${network}` : `${network} → ${link.name}`;
}

function crossingEdges(flows: readonly TaintFlow[], links: readonly CrossingLink[], tokens: Map<string, TokenInfo>, home: number): GraphEdge[] {
  const byNode = new Map(links.map((link) => [link.node.toLowerCase(), link]));
  const seen = new Set<string>();
  const out: GraphEdge[] = [];
  for (const flow of flows) {
    const crossing = byNode.get((isBridgePlace(flow.to) ? flow.to : flow.from).toLowerCase());
    if (!crossing || (!isBridgePlace(flow.to) && !isBridgePlace(flow.from))) continue;
    const key = [flow.tx_hash, flow.from, flow.to, flow.slot].join('|');
    if (seen.has(key)) continue;
    seen.add(key);
    const chain = flow.chain_id ?? home;
    const token = flow.asset.kind === 'native' ? undefined : tokens.get((flow.asset.id ?? '').toLowerCase());
    const native = nativeOf(chain);
    const isNative = flow.asset.kind === 'native' || flow.asset.id?.endsWith(':native');
    out.push({
      kind: 'crossing',
      tx_hash: flow.tx_hash,
      block_number: flow.block_number,
      timestamp: flow.timestamp,
      succeeded: true,
      ...(chain === home ? {} : { chain_id: chain }),
      from: flow.from,
      to: flow.to,
      token: flow.asset.kind === 'native' ? null : flow.asset.kind === 'issued' ? `asset:${flow.asset.id ?? ''}` : flow.asset.id ?? '',
      amount: flow.amount,
      symbol: isNative ? native.symbol : token?.symbol ?? '',
      decimals: isNative ? native.decimals : token?.decimals ?? null,
      crossing,
    });
  }
  return out;
}

export function joinPeers(payload: TracePayload, home: number, fallback?: (timestamp: number) => number): GraphResponse {
  const { peers = [], ...trace } = payload;
  const links = trace.crossings ?? [];
  if (peers.length === 0 && links.length === 0) return trace;

  const near = nearestBlock(trace.edges, fallback ?? (() => trace.span.from_block));
  const nodes: GraphNode[] = [...trace.nodes];
  const edges: GraphEdge[] = [...trace.edges];
  const tags: GraphTag[] = [...(trace.tags ?? [])];
  const swaps: SettledSwap[] = [...(trace.swaps ?? [])];
  const homeIsEvm = !TRON_CHAINS.has(home);
  const own = new Set(trace.nodes.map((node) => node.address.toLowerCase()));
  let truncated = trace.truncated;
  let unknown = trace.inner_unknown ?? 0;

  for (const { chain_id: chain, graph } of peers) {
    const twins = homeIsEvm && !TRON_CHAINS.has(chain);
    for (const node of graph.nodes) {
      const twin = twins && own.has(node.address.toLowerCase());
      nodes.push({
        ...node,
        address: remotePlace(chain, node.address),
        root: false,
        labels: twin ? [...node.labels, { value: 'Same address on another chain', source: TWIN_SOURCE }] : node.labels,
      });
    }
    edges.push(...graph.edges.map((edge) => moveEdge(edge, chain, near)));
    swaps.push(...(graph.swaps ?? []).map((swap) => moveSwap(swap, chain, near)));
    tags.push(...(graph.tags ?? []).map((tag) => (tag.subject_kind === 'address' ? { ...tag, subject: remotePlace(chain, tag.subject) } : tag)));
    truncated ||= graph.truncated;
    unknown += graph.inner_unknown ?? 0;
  }

  const taint = trace.taint && moveTaint(trace.taint, home, near);
  const known = new Set(nodes.map((node) => node.address.toLowerCase()));
  const passed = crossingEdges(taint?.flows ?? [], links, tokensOf(edges), home);
  edges.push(...passed);
  for (const link of links) {
    if (known.has(link.node.toLowerCase())) continue;
    known.add(link.node.toLowerCase());
    nodes.push({ address: link.node, labels: [{ value: crossingTitle(link), source: link.source.name }], depth: 1, root: false, expanded: false });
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
  for (const edge of passed) {
    const ends = edgeEndpoints(edge);
    for (const id of ends ? [ends.from, ends.to] : []) {
      if (known.has(id.toLowerCase())) continue;
      known.add(id.toLowerCase());
      nodes.push({ address: id, labels: [], depth: 1, root: false, expanded: false });
    }
  }
  return { ...trace, nodes, edges, tags, swaps, truncated, inner_unknown: unknown, taint };
}

export function foldCrossed(graph: GraphResponse | null): GraphResponse | null {
  if (!graph) return null;
  const crossed = graph.edges.filter((edge) => edge.kind === 'crossing');
  if (crossed.length === 0) return graph;
  const waiting = new Map<string, number>();
  const keyOf = (edge: GraphEdge, role: 'from' | 'to'): string | null => {
    const ends = edgeEndpoints(edge);
    const transfer = edgeTransfer(edge);
    return ends && transfer ? [edge.tx_hash.toLowerCase(), role, ends[role].toLowerCase(), transfer.key.toLowerCase(), transfer.amount].join('|') : null;
  };
  for (const edge of crossed) {
    const key = keyOf(edge, isBridgePlace(edge.to) ? 'from' : 'to');
    if (key) waiting.set(key, (waiting.get(key) ?? 0) + 1);
  }
  const edges = graph.edges.filter((edge) => {
    if (edge.kind === 'crossing' || !edge.succeeded) return true;
    for (const role of ['from', 'to'] as const) {
      const key = keyOf(edge, role);
      const left = key ? waiting.get(key) ?? 0 : 0;
      if (key && left > 0) {
        waiting.set(key, left - 1);
        return false;
      }
    }
    return true;
  });
  return { ...graph, edges };
}

export function crossingAmounts(graph: GraphResponse | null, link: CrossingLink): string[] {
  const seen = new Set<string>();
  for (const edge of graph?.edges ?? []) {
    if (edge.kind !== 'crossing' || edge.crossing.node.toLowerCase() !== link.node.toLowerCase()) continue;
    seen.add(formatAmount(parseWei(edge.amount), edge.decimals, edge.symbol));
  }
  return [...seen];
}

export function crossingOf(graph: GraphResponse | null | undefined, id: string): CrossingLink | null {
  if (!id.startsWith(BRIDGE_PREFIX)) return null;
  return graph?.crossings?.find((link) => link.node.toLowerCase() === id.toLowerCase()) ?? null;
}

export function homeOf(chain: number | null | undefined): number {
  return chain ?? homeChain() ?? 1;
}
