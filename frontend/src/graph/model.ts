import type { FiatFloor, FloorVerdict } from '../lib/fiat';
import {
  ETH_ASSET,
  contractAddressesOf,
  edgeEndpoints,
  edgeFlavor,
  edgeTransfer,
  type EdgeTransfer,
} from '../api/edges';
import type { AddressLabel, GraphEdge, GraphResponse, GraphTag, TaintAsset } from '../api/types';
import { shortAddress, weiToEth } from '../lib/format';
import { nativeSymbol } from '../lib/chain';
import { isBridgePlace } from '../lib/place';
import { isSwapNode, tokenSymbol } from '../lib/swapNodes';

export type NodeKind = 'contract' | 'eoa' | 'swap';

export type QuietTone = 'approval' | 'wrap' | 'call' | 'deployment' | 'system';

export type LinkTone = 'eth' | 'token' | 'mixed' | 'swap' | QuietTone;

export const QUIET_TONES: readonly QuietTone[] = ['approval', 'wrap', 'call', 'deployment', 'system'];

export type QuietCounts = Record<QuietTone, number>;

export function noQuiet(): QuietCounts {
  return { approval: 0, wrap: 0, call: 0, deployment: 0, system: 0 };
}

export function isQuiet(tone: LinkTone): tone is QuietTone {
  return (QUIET_TONES as readonly string[]).includes(tone);
}

export type TaintRole = 'seed' | 'origin' | 'holder' | 'sink' | 'transit' | 'touched';

export interface AssetFlow {
  key: string;
  symbol: string;
  decimals: number | null;
  native: boolean;
  amount: bigint;
  count: number;
}

export interface GraphNode {
  id: string;
  systemLabels: AddressLabel[];
  kind: NodeKind;
  root: boolean;
  tags: GraphTag[];
  depth: number;
  expanded: boolean;
  inCount: number;
  outCount: number;
  valueIn: bigint;
  valueOut: bigint;

  assetsIn: Map<string, AssetFlow>;
  assetsOut: Map<string, AssetFlow>;

  turnover: number;
  taint: TaintRole | null;
  taintStep: number | null;
  taintIn: Map<string, bigint>;
  taintHeld: Map<string, bigint>;
  taintFunded: Map<string, bigint>;

  degree: number;
  firstBlock: number;
  lastBlock: number;
  firstSeen: number;
  lastSeen: number;
  r: number;

  index?: number;
  x: number;
  y: number;
  vx: number;
  vy: number;
  fx?: number | null;
  fy?: number | null;
}

export interface GraphLink {
  id: string;
  source: GraphNode;
  target: GraphNode;
  txs: GraphEdge[];
  tags: GraphTag[];
  count: number;

  value: bigint;
  assets: AssetFlow[];

  weight: number;
  taint: number;

  transfers: number;
  swaps: number;
  quiet: QuietCounts;
  failed: number;
  tone: LinkTone;
  width: number;

  curve: number;
  selfLoop: boolean;
}

export interface GraphStats {
  nodes: number;
  links: number;
  txs: number;
  contracts: number;
  volume: bigint;
  assets: AssetFlow[];
  transfers: number;
  tokenTransfers: number;
  swaps: number;
  calls: number;
  approvals: number;
  deployments: number;
  systemActions: number;
  minBlock: number;
  maxBlock: number;
  firstSeen: number;
  lastSeen: number;

  hiddenNodes: number;
  hiddenTxs: number;
  failedTxs: number;
  unpricedTxs: number;
  tagKeys: string[];
}

export type LabelFilter = 'any' | 'labeled' | 'unlabeled';

export interface BlockWindow {
  from: number;
  to: number;
}

export interface GraphFilters {
  focus: string;

  minEth: number;

  minFiat: FiatFloor | null;

  showNative: boolean;

  showTokens: boolean;

  showSwaps: boolean;

  showApprovals: boolean;

  showCalls: boolean;

  showDeployments: boolean;

  showSystem: boolean;

  showFailed: boolean;

  showEoas: boolean;

  showContracts: boolean;

  asset: string;

  minDegree: number;

  minLinkTxs: number;

  maxHops: number | null;

  labels: LabelFilter;

  hideSelfLoops: boolean;

  tag: string;

  hideIsolated: boolean;

  window: BlockWindow | null;
}

export interface GraphModel {
  nodes: GraphNode[];
  links: GraphLink[];
  byId: Map<string, GraphNode>;
  linksByNode: Map<string, GraphLink[]>;
  neighbors: Map<string, Set<string>>;
  stats: GraphStats;
  taint: boolean;
}

export interface NodePosition {
  x: number;
  y: number;
  vx?: number;
  vy?: number;
  fx?: number | null;
  fy?: number | null;
}

export const EMPTY_MODEL: GraphModel = {
  nodes: [],
  links: [],
  byId: new Map(),
  linksByNode: new Map(),
  neighbors: new Map(),
  taint: false,
  stats: {
    nodes: 0,
    links: 0,
    txs: 0,
    contracts: 0,
    volume: 0n,
    assets: [],
    transfers: 0,
    tokenTransfers: 0,
    swaps: 0,
    calls: 0,
    approvals: 0,
    deployments: 0,
    systemActions: 0,
    minBlock: 0,
    maxBlock: 0,
    firstSeen: 0,
    lastSeen: 0,
    hiddenNodes: 0,
    hiddenTxs: 0,
    failedTxs: 0,
    unpricedTxs: 0,
    tagKeys: [],
  },
};

export const DEFAULT_FILTERS: GraphFilters = {
  focus: '',
  minEth: 0,
  minFiat: null,
  showNative: true,
  showTokens: true,
  showSwaps: true,
  showApprovals: true,
  showCalls: true,
  showDeployments: true,
  showSystem: true,
  showFailed: true,
  showEoas: true,
  showContracts: true,
  asset: '',
  minDegree: 0,
  minLinkTxs: 0,
  maxHops: null,
  labels: 'any',
  hideSelfLoops: false,
  tag: '',
  hideIsolated: true,
  window: null,
};

export interface Forced {
  nodes: ReadonlySet<string>;
  links: ReadonlyMap<string, GraphEdge[]>;
}

const NODE_MIN_R = 4.5;
const SWAP_R = 6.5;
const SWAP_MANY_R = 10;
const NODE_MAX_GROWTH = 13;
const FOCUS_BONUS = 3;

function swapRadius(count: number): number {
  return count > 1 ? SWAP_MANY_R + Math.min(4, Math.log2(count) * 0.6) : SWAP_R;
}

function blank(id: string, kind: NodeKind, root: boolean): GraphNode {
  return {
    id,
    systemLabels: [],
    kind,
    root,
    tags: [],
    depth: 0,
    expanded: false,
    inCount: 0,
    outCount: 0,
    valueIn: 0n,
    valueOut: 0n,
    assetsIn: new Map(),
    assetsOut: new Map(),
    turnover: 0,
    taint: null,
    taintStep: null,
    taintIn: new Map(),
    taintHeld: new Map(),
    taintFunded: new Map(),
    degree: 0,
    firstBlock: Number.POSITIVE_INFINITY,
    lastBlock: 0,
    firstSeen: Number.POSITIVE_INFINITY,
    lastSeen: 0,
    r: NODE_MIN_R,
    x: Number.NaN,
    y: Number.NaN,
    vx: 0,
    vy: 0,
  };
}

function bump(into: Map<string, AssetFlow>, transfer: EdgeTransfer): void {
  let flow = into.get(transfer.key);
  if (!flow) {
    flow = {
      key: transfer.key,
      symbol: transfer.symbol,
      decimals: transfer.decimals,
      native: transfer.native,
      amount: 0n,
      count: 0,
    };
    into.set(transfer.key, flow);
  }
  flow.amount += transfer.amount;
  flow.count += 1;
}

function merge(into: Map<string, AssetFlow>, flows: Iterable<AssetFlow>): void {
  for (const flow of flows) {
    const current = into.get(flow.key);
    if (current) {
      current.amount += flow.amount;
      current.count += flow.count;
    } else {
      into.set(flow.key, { ...flow });
    }
  }
}

export function sortedAssets(flows: Iterable<AssetFlow>): AssetFlow[] {
  return [...flows].sort((a, b) => {
    if (a.native !== b.native) return a.native ? -1 : 1;
    if (a.count !== b.count) return b.count - a.count;
    return a.symbol.localeCompare(b.symbol);
  });
}

function toneOf(ethCount: number, tokenCount: number, transfers: number, swaps: number, quiet: QuietCounts): LinkTone {
  if (swaps > 0) return 'swap';
  if (transfers === 0) {
    const loudest = QUIET_TONES.find((tone) => quiet[tone] > 0);
    if (loudest) return loudest;
  }
  if (ethCount > 0 && tokenCount > 0) return 'mixed';
  return tokenCount > 0 ? 'token' : 'eth';
}

export function buildGraph(
  response: GraphResponse,
  filters: GraphFilters,
  previous?: Map<string, NodePosition>,
  judge?: ((edge: GraphEdge) => FloorVerdict | null) | null,
  forced?: Forced | null,
): GraphModel {
  const focus = filters.focus.trim().toLowerCase();
  const walked = new Map(
    response.nodes.map((node) => [node.address.toLowerCase(), node] as const),
  );
  const roots = new Set(
    response.nodes.filter((node) => node.root).map((node) => node.address.toLowerCase()),
  );
  const minWei =
    filters.minEth > 0
      ? BigInt(Math.round(filters.minEth * 1e6)) * 10n ** 12n
      : 0n;

  const contracts = new Set<string>();
  for (const edge of response.edges) {
    for (const address of contractAddressesOf(edge)) contracts.add(address.toLowerCase());
  }
  for (const edges of forced?.links.values() ?? []) {
    for (const edge of edges) for (const address of contractAddressesOf(edge)) contracts.add(address.toLowerCase());
  }

  const kindOf = (id: string): NodeKind => (isSwapNode(id) ? 'swap' : isBridgePlace(id) || contracts.has(id) ? 'contract' : 'eoa');
  const isRoot = (id: string) => id === focus || roots.has(id);
  const asset = filters.asset.trim().toLowerCase();
  const span = filters.window;

  const addressTags = new Map<string, GraphTag[]>();
  const txTags = new Map<string, GraphTag[]>();
  for (const tag of response.tags ?? []) {
    const into = tag.subject_kind === 'address' ? addressTags : txTags;
    const id = tag.subject.toLowerCase();
    const list = into.get(id);
    if (list) list.push(tag);
    else into.set(id, [tag]);
  }
  const wantedTag = filters.tag.trim();
  const tagged = (tags: GraphTag[] | undefined) =>
    tags?.some((tag) => tag.key === wantedTag || tag.key.startsWith(`${wantedTag}.`)) ?? false;

  const nodeAllowed = (id: string): boolean => {
    if (isRoot(id) || isSwapNode(id) || isBridgePlace(id)) return true;
    const kind = kindOf(id);
    if (kind === 'eoa' && !filters.showEoas) return false;
    if (kind === 'contract' && !filters.showContracts) return false;
    const seen = walked.get(id);
    if (filters.maxHops !== null && (seen?.depth ?? 0) > filters.maxHops) return false;
    if (filters.labels !== 'any') {
      const labeled = (seen?.labels ?? []).some((label) => label.value.trim() !== '');
      if (labeled !== (filters.labels === 'labeled')) return false;
    }
    return true;
  };

  const assetAllowed = (edge: GraphEdge): boolean => {
    if (asset === '') return true;
    if (edge.kind === 'swap_leg') {
      const { token_in, symbol_in, token_out, symbol_out, extras } = edge.swap;
      const sides = [[token_in, symbol_in], [token_out, symbol_out], ...(extras ?? []).map(({ token, symbol }) => [token, symbol])];
      return sides.some(([token, symbol]) => token.toLowerCase() === asset || tokenSymbol(token, symbol).toLowerCase().includes(asset));
    }
    if (edge.kind === 'contract_interaction' && (edge.action.kind === 'approval' || edge.action.kind === 'wrap' || edge.action.kind === 'unwrap')) {
      return edge.action.token.toLowerCase() === asset || edge.action.token_name.toLowerCase().includes(asset);
    }
    const transfer = edgeTransfer(edge);
    if (!transfer) return false;
    return transfer.symbol.toLowerCase().includes(asset) || transfer.key.toLowerCase() === asset;
  };

  const taint = taintIndex(response);

  const byId = new Map<string, GraphNode>();
  const touch = (id: string): GraphNode => {
    let node = byId.get(id);
    if (!node) {
      node = blank(id, kindOf(id), isRoot(id));
      node.taint = taint?.roles.get(id) ?? null;
      node.taintStep = taint?.steps.get(id) ?? null;
      node.taintIn = taint?.received.get(id) ?? new Map();
      node.taintHeld = taint?.held.get(id) ?? new Map();
      node.taintFunded = taint?.funded.get(id) ?? new Map();
      const seed = previous?.get(id);
      if (seed) {
        node.x = seed.x;
        node.y = seed.y;
        node.vx = seed.vx ?? 0;
        node.vy = seed.vy ?? 0;
        node.fx = seed.fx;
        node.fy = seed.fy;
      }
      byId.set(id, node);
    }
    return node;
  };

  const bundles = new Map<string, GraphLink>();
  const bundleAssets = new Map<string, Map<string, AssetFlow>>();
  const ethCounts = new Map<string, number>();
  const tokenCounts = new Map<string, number>();
  const failedTokens = new Set<string>();
  let hiddenTxs = 0;
  let unpricedTxs = 0;
  const rejected = new Set<GraphEdge>();

  const consider = (edge: GraphEdge, must: boolean) => {
    const endpoints = edgeEndpoints(edge);
    if (!endpoints) {
      hiddenTxs += 1;
      return;
    }

    const flavor = edgeFlavor(edge);
    const from = endpoints.from.toLowerCase();
    const to = endpoints.to.toLowerCase();
    const allowed = must ||
      (flavor === 'native'
        ? filters.showNative
        : flavor === 'token'
          ? filters.showTokens
          : flavor === 'swap'
            ? filters.showSwaps
            : flavor === 'deployment'
              ? filters.showDeployments
              : flavor === 'approval'
                ? filters.showApprovals
                : flavor === 'crossing'
                  ? true
                : flavor === 'system'
                  ? filters.showSystem
                  : filters.showCalls)
      && (edge.succeeded || filters.showFailed)
      && (!span || (edge.block_number >= span.from && edge.block_number <= span.to))
      && !(filters.hideSelfLoops && from === to)
      && assetAllowed(edge)
      && (wantedTag === ''
        || tagged(txTags.get(edge.tx_hash.toLowerCase()))
        || tagged(addressTags.get(from))
        || tagged(addressTags.get(to)))
      && nodeAllowed(from)
      && nodeAllowed(to);
    const verdict = allowed && !must && judge ? judge(edge) : null;
    if (!allowed || verdict === 'below') {
      hiddenTxs += 1;
      rejected.add(edge);
      return;
    }
    if (must && rejected.has(edge)) hiddenTxs -= 1;
    if (verdict === 'unpriced') unpricedTxs += 1;

    const key = `${from}>${to}`;
    let bundle = bundles.get(key);
    if (!bundle) {
      bundle = {
        id: key,
        source: touch(from),
        target: touch(to),
        txs: [],
        tags: [],
        count: 0,
        value: 0n,
        assets: [],
        weight: 0,
        taint: 0,
        transfers: 0,
        swaps: 0,
        quiet: noQuiet(),
        failed: 0,
        tone: 'call',
        width: 1,
        curve: 0,
        selfLoop: from === to,
      };
      bundles.set(key, bundle);
      bundleAssets.set(key, new Map());
    }

    bundle.txs.push(edge);
    const share = taint?.shares.get(`${edge.tx_hash.toLowerCase()}|${isSwapNode(from) ? '' : from}>${isSwapNode(to) ? '' : to}`) ?? 0;
    if (share > bundle.taint) bundle.taint = share;
    bundle.tags.push(...(txTags.get(edge.tx_hash.toLowerCase()) ?? []));
    bundle.count += 1;
    if (!edge.succeeded) bundle.failed += 1;

    const transfer = edge.succeeded ? edgeTransfer(edge) : null;
    if (transfer) {
      bundle.transfers += 1;
      if (transfer.native) {
        bundle.value += transfer.amount;
        ethCounts.set(key, (ethCounts.get(key) ?? 0) + 1);
      } else {
        tokenCounts.set(key, (tokenCounts.get(key) ?? 0) + 1);
      }
      bump(bundleAssets.get(key)!, transfer);
      if (flavor === 'swap' && isSwapNode(to)) bundle.swaps += 1;
    } else if (flavor === 'swap') {
      bundle.swaps += 1;
    } else if (flavor === 'token') {
      failedTokens.add(key);
    } else if (flavor !== 'native' && flavor !== 'protocol' && flavor !== 'crossing') {
      bundle.quiet[flavor] += 1;
    }
  };

  for (const edge of response.edges) consider(edge, false);
  for (const [id, edges] of forced?.links ?? []) {
    if (!bundles.has(id)) for (const edge of edges) consider(edge, true);
  }

  let links: GraphLink[] = [];
  for (const bundle of bundles.values()) {
    const flows = bundleAssets.get(bundle.id)!;
    const carriesToken = [...flows.values()].some((flow) => !flow.native);
    if (
      !forced?.links.has(bundle.id)
      && ((minWei > 0n && !carriesToken && bundle.value < minWei)
        || bundle.count < filters.minLinkTxs)
    ) {
      hiddenTxs += bundle.count;
      continue;
    }
    bundle.weight = weiToEth(bundle.value);
    bundle.assets = sortedAssets(flows.values());
    bundle.tone = isSwapNode(bundle.source.id) ? 'swap' : toneOf(
      ethCounts.get(bundle.id) ?? 0,
      tokenCounts.get(bundle.id) ?? (bundle.transfers === 0 && failedTokens.has(bundle.id) ? 1 : 0),
      bundle.transfers,
      bundle.swaps,
      bundle.quiet,
    );
    links.push(bundle);
  }

  if (filters.minDegree > 1) {
    const peers = new Map<string, Set<string>>();
    const meet = (a: string, b: string) => {
      if (a === b) return;
      const set = peers.get(a);
      if (set) set.add(b);
      else peers.set(a, new Set([b]));
    };
    for (const link of links) {
      meet(link.source.id, link.target.id);
      meet(link.target.id, link.source.id);
    }
    const weak = (node: GraphNode) => !node.root && node.kind !== 'swap' && !forced?.nodes.has(node.id) && (peers.get(node.id)?.size ?? 0) < filters.minDegree;
    const kept = links.filter((link) => !weak(link.source) && !weak(link.target));
    hiddenTxs += links.reduce((sum, link) => sum + link.count, 0) - kept.reduce((sum, link) => sum + link.count, 0);
    for (const [id, node] of byId) if (weak(node)) byId.delete(id);
    links = kept;
  }

  const kept = new Set<string>();
  const neighbors = new Map<string, Set<string>>();
  const linksByNode = new Map<string, GraphLink[]>();
  const attach = (id: string, link: GraphLink) => {
    kept.add(id);
    const list = linksByNode.get(id);
    if (list) list.push(link);
    else linksByNode.set(id, [link]);
  };
  const relate = (a: string, b: string) => {
    const set = neighbors.get(a);
    if (set) set.add(b);
    else neighbors.set(a, new Set([b]));
  };

  const totalAssets = new Map<string, AssetFlow>();
  let volume = 0n;
  let minBlock = Number.POSITIVE_INFINITY;
  let maxBlock = 0;
  let firstSeen = Number.POSITIVE_INFINITY;
  let lastSeen = 0;

  for (const link of links) {
    const source = link.source;
    const target = link.target;

    source.outCount += link.count;
    source.valueOut += link.value;
    target.inCount += link.count;
    target.valueIn += link.value;

    merge(source.assetsOut, link.assets);
    merge(target.assetsIn, link.assets);
    merge(totalAssets, link.assets);
    volume += link.value;

    for (const edge of link.txs) {
      if (edge.block_number < minBlock) minBlock = edge.block_number;
      if (edge.block_number > maxBlock) maxBlock = edge.block_number;
      if (edge.timestamp && edge.timestamp < firstSeen) firstSeen = edge.timestamp;
      if (edge.timestamp > lastSeen) lastSeen = edge.timestamp;
      for (const node of [source, target]) {
        if (edge.block_number < node.firstBlock) node.firstBlock = edge.block_number;
        if (edge.block_number > node.lastBlock) node.lastBlock = edge.block_number;
        if (edge.timestamp && edge.timestamp < node.firstSeen) node.firstSeen = edge.timestamp;
        if (edge.timestamp > node.lastSeen) node.lastSeen = edge.timestamp;
      }
    }

    attach(source.id, link);
    if (target.id !== source.id) attach(target.id, link);
    relate(source.id, target.id);
    relate(target.id, source.id);
  }

  if (filters.hideIsolated) {
    for (const [id, node] of byId) {
      if (!kept.has(id) && !node.root) byId.delete(id);
    }
  } else {
    for (const raw of response.nodes) {
      const id = raw.address.toLowerCase();
      if (nodeAllowed(id)) touch(id);
    }
  }
  for (const id of byId.keys()) if (isSwapNode(id) && !kept.has(id)) byId.delete(id);
  for (const id of forced?.nodes ?? []) if (!isSwapNode(id)) touch(id);

  for (const id of roots) touch(id);

  const nodes = [...byId.values()];
  for (const node of nodes) {
    const seen = walked.get(node.id);
    node.systemLabels = seen?.labels ?? [];
    node.tags = addressTags.get(node.id) ?? [];
    node.depth = seen?.depth ?? 0;
    node.expanded = seen?.expanded ?? false;
  }
  let maxTurnover = 0;
  let maxDegree = 0;
  let maxNodeTxs = 0;
  let maxLinkWeight = 0;
  let maxLinkCount = 0;
  for (const node of nodes) {
    node.turnover = weiToEth(node.valueIn + node.valueOut);
    node.degree = neighbors.get(node.id)?.size ?? 0;
    if (node.firstBlock === Number.POSITIVE_INFINITY) node.firstBlock = 0;
    if (node.firstSeen === Number.POSITIVE_INFINITY) node.firstSeen = 0;
    if (node.turnover > maxTurnover) maxTurnover = node.turnover;
    if (node.degree > maxDegree) maxDegree = node.degree;
    const txs = node.inCount + node.outCount;
    if (txs > maxNodeTxs) maxNodeTxs = txs;
  }
  for (const link of links) {
    if (link.weight > maxLinkWeight) maxLinkWeight = link.weight;
    if (link.count > maxLinkCount) maxLinkCount = link.count;
  }

  for (const node of nodes) {
    const byValue = maxTurnover > 0 ? Math.sqrt(node.turnover / maxTurnover) : 0;
    const byDegree = maxDegree > 0 ? Math.sqrt(node.degree / maxDegree) : 0;
    const byTxs =
      maxNodeTxs > 0 ? Math.sqrt((node.inCount + node.outCount) / maxNodeTxs) : 0;
    node.r =
      NODE_MIN_R +
      NODE_MAX_GROWTH * Math.max(byValue, byDegree * 0.7, byTxs * 0.55) +
      (node.root ? FOCUS_BONUS : 0);
    if (node.kind === 'swap') node.r = swapRadius(node.inCount);
  }
  for (const link of links) {
    const byValue = maxLinkWeight > 0 ? Math.sqrt(link.weight / maxLinkWeight) : 0;
    const byCount = maxLinkCount > 0 ? Math.sqrt(link.count / maxLinkCount) : 0;
    link.width = 1 + 4 * Math.max(byValue, byCount * 0.7);
  }

  assignCurves(links);
  seedPositions(nodes);

  const hiddenNodes = Math.max(
    0,
    new Set(response.nodes.map((n) => n.address.toLowerCase())).size - nodes.length,
  );

  const transfers = links.reduce((sum, link) => sum + link.transfers, 0);
  const tokenTransfers = [...totalAssets.values()]
    .filter((flow) => !flow.native)
    .reduce((sum, flow) => sum + flow.count, 0);

  return {
    nodes,
    links,
    byId,
    linksByNode,
    neighbors,
    taint: taint !== null,
    stats: {
      nodes: nodes.length,
      links: links.length,
      txs: links.reduce((sum, link) => sum + link.count, 0),
      contracts: nodes.filter((n) => n.kind === 'contract').length,
      volume,
      assets: sortedAssets(totalAssets.values()),
      transfers,
      tokenTransfers,
      swaps: links.reduce((sum, link) => sum + link.swaps, 0),
      calls: links.reduce((sum, link) => sum + link.quiet.call, 0),
      approvals: links.reduce((sum, link) => sum + link.quiet.approval, 0),
      deployments: links.reduce((sum, link) => sum + link.quiet.deployment, 0),
      systemActions: links.reduce((sum, link) => sum + link.quiet.system, 0),
      minBlock: Number.isFinite(minBlock) ? minBlock : 0,
      maxBlock,
      firstSeen: Number.isFinite(firstSeen) ? firstSeen : 0,
      lastSeen,
      hiddenNodes,
      hiddenTxs,
      unpricedTxs,
      failedTxs: links.reduce((sum, link) => sum + link.failed, 0),
      tagKeys: [...new Set((response.tags ?? []).map((tag) => tag.key))].sort(),
    },
  };
}

interface TaintIndex {
  roles: Map<string, TaintRole>;
  steps: Map<string, number>;
  shares: Map<string, number>;
  received: Map<string, Map<string, bigint>>;
  held: Map<string, Map<string, bigint>>;
  funded: Map<string, Map<string, bigint>>;
}

export function taintAssetKey(asset: TaintAsset): string {
  if (asset.kind === 'native') return ETH_ASSET;
  if (asset.kind === 'issued') return `asset:${asset.id ?? ''}`;
  return (asset.id ?? '').toLowerCase();
}

function addTo(into: Map<string, Map<string, bigint>>, address: string, key: string, amount: bigint): void {
  let byAsset = into.get(address);
  if (!byAsset) {
    byAsset = new Map();
    into.set(address, byAsset);
  }
  byAsset.set(key, (byAsset.get(key) ?? 0n) + amount);
}

function parseAmount(raw: string): bigint {
  try {
    return BigInt(raw);
  } catch {
    return 0n;
  }
}

function taintIndex(response: GraphResponse): TaintIndex | null {
  const info = response.taint;
  if (!info) return null;

  const roles = new Map<string, TaintRole>();
  const steps = new Map<string, number>();
  const shares = new Map<string, number>();
  const received = new Map<string, Map<string, bigint>>();
  const held = new Map<string, Map<string, bigint>>();
  const funded = new Map<string, Map<string, bigint>>();
  const flows = [...info.flows].sort(
    (left, right) => left.timestamp - right.timestamp || left.block_number - right.block_number || left.slot - right.slot,
  );

  for (const flow of flows) {
    roles.set((flow.direction === 'backward' ? flow.from : flow.to).toLowerCase(), 'touched');
  }
  for (const holding of info.holdings) {
    const amount = parseAmount(holding.tainted);
    if (amount <= 0n) continue;
    roles.set(holding.address.toLowerCase(), 'holder');
    addTo(held, holding.address.toLowerCase(), taintAssetKey(holding.asset), amount);
  }
  for (const origin of info.origins ?? []) {
    const amount = parseAmount(origin.amount);
    if (amount <= 0n) continue;
    roles.set(origin.address.toLowerCase(), 'origin');
    addTo(funded, origin.address.toLowerCase(), taintAssetKey(origin.asset), amount);
  }
  for (const address of info.transit) roles.set(address.toLowerCase(), 'transit');
  for (const address of info.sinks) {
    const id = address.toLowerCase();
    if (roles.get(id) !== 'origin') roles.set(id, 'sink');
  }
  for (const address of info.seeds) {
    roles.set(address.toLowerCase(), 'seed');
    steps.set(address.toLowerCase(), 0);
  }

  for (const flow of flows) {
    const from = flow.from.toLowerCase();
    const to = flow.to.toLowerCase();
    const key = `${flow.tx_hash.toLowerCase()}|${from}>${to}`;
    const hash = flow.tx_hash.toLowerCase();
    for (const id of [key, `${hash}|${from}>`, `${hash}|>${to}`]) shares.set(id, Math.max(shares.get(id) ?? 0, flow.share_bps / 10_000));
    if (flow.direction !== 'backward') addTo(received, to, taintAssetKey(flow.asset), parseAmount(flow.tainted));
  }

  const forward = flows.filter((flow) => flow.direction !== 'backward');
  const backward = flows.filter((flow) => flow.direction === 'backward').reverse();
  for (let pass = 0; pass < 4; pass += 1) {
    for (const flow of forward) {
      const before = steps.get(flow.from.toLowerCase());
      if (before === undefined || before < 0) continue;
      const to = flow.to.toLowerCase();
      const known = steps.get(to);
      if (known === undefined || (known >= 0 && known > before + 1)) steps.set(to, before + 1);
    }
    for (const flow of backward) {
      const before = steps.get(flow.to.toLowerCase());
      if (before === undefined || before > 0) continue;
      const from = flow.from.toLowerCase();
      const known = steps.get(from);
      if (known === undefined || (known <= 0 && known < before - 1)) steps.set(from, before - 1);
    }
  }

  return { roles, steps, shares, received, held, funded };
}

/** Hides nodes only in the current canvas; API data and investigation roots stay untouched. */
export function detachedModel(model: GraphModel, previous?: ReadonlyMap<string, GraphNode>): GraphModel {
  const byId = new Map<string, GraphNode>();
  const nodes = model.nodes.map((node) => {
    const before = previous?.get(node.id);
    const copy: GraphNode = before
      ? { ...node, x: before.x, y: before.y, vx: 0, vy: 0, fx: before.fx ?? null, fy: before.fy ?? null }
      : { ...node, vx: 0, vy: 0, fx: null, fy: null };
    byId.set(copy.id, copy);
    return copy;
  });
  const copies = new Map<GraphLink, GraphLink>();
  const links = model.links.map((link) => {
    const copy: GraphLink = { ...link, source: byId.get(link.source.id) ?? link.source, target: byId.get(link.target.id) ?? link.target };
    copies.set(link, copy);
    return copy;
  });
  const linksByNode = new Map<string, GraphLink[]>();
  for (const [id, list] of model.linksByNode) linksByNode.set(id, list.map((link) => copies.get(link) ?? link));
  return { ...model, nodes, links, byId, linksByNode };
}

export function withoutNodes(model: GraphModel, removed: Set<string>, forced?: Forced | null): GraphModel {
  if (removed.size === 0) return model;
  const links = model.links.filter((link) => (!removed.has(link.source.id) && !removed.has(link.target.id)) || forced?.links.has(link.id));
  const tied = new Set(links.flatMap((link) => [link.source.id, link.target.id]));
  const nodes = model.nodes.filter((node) => (node.kind === 'swap' ? tied.has(node.id) : !removed.has(node.id) || forced?.nodes.has(node.id)));
  const byId = new Map(nodes.map((node) => [node.id, node]));
  const linksByNode = new Map(nodes.map((node) => [node.id, [] as GraphLink[]]));
  const neighbors = new Map(nodes.map((node) => [node.id, new Set<string>()]));
  for (const link of links) {
    linksByNode.get(link.source.id)?.push(link);
    linksByNode.get(link.target.id)?.push(link);
    neighbors.get(link.source.id)?.add(link.target.id);
    neighbors.get(link.target.id)?.add(link.source.id);
  }
  return {
    ...model,
    nodes,
    links,
    byId,
    linksByNode,
    neighbors,
    stats: { ...model.stats, nodes: nodes.length, links: links.length, txs: links.reduce((sum, link) => sum + link.count, 0) },
  };
}

export function edgesOf(model: GraphModel, id: string): { incoming: GraphEdge[]; outgoing: GraphEdge[] } {
  const incoming: GraphEdge[] = [];
  const outgoing: GraphEdge[] = [];
  for (const link of model.linksByNode.get(id) ?? []) {
    if (link.target.id === id) incoming.push(...link.txs);
    if (link.source.id === id) outgoing.push(...link.txs);
  }
  return { incoming, outgoing };
}

export function netFlow(node: GraphNode): AssetFlow[] {
  const keys = new Set([...node.assetsIn.keys(), ...node.assetsOut.keys()]);
  const out: AssetFlow[] = [];
  for (const key of keys) {
    const inflow = node.assetsIn.get(key);
    const outflow = node.assetsOut.get(key);
    const sample = inflow ?? outflow;
    if (!sample) continue;
    out.push({
      key,
      symbol: sample.symbol,
      decimals: sample.decimals,
      native: sample.native,
      amount: (inflow?.amount ?? 0n) - (outflow?.amount ?? 0n),
      count: (inflow?.count ?? 0) + (outflow?.count ?? 0),
    });
  }
  return sortedAssets(out);
}

export function assetLabel(flow: AssetFlow): string {
  if (flow.native) return nativeSymbol();
  return flow.symbol.length > 16 ? shortAddress(flow.symbol, 6, 4) : flow.symbol;
}

function assignCurves(links: GraphLink[]): void {
  const pairs = new Map<string, number>();
  for (const link of links) {
    const a = link.source.id;
    const b = link.target.id;
    const key = a < b ? `${a}|${b}` : `${b}|${a}`;
    pairs.set(key, (pairs.get(key) ?? 0) + 1);
  }
  for (const link of links) {
    if (link.selfLoop) continue;
    const a = link.source.id;
    const b = link.target.id;
    const key = a < b ? `${a}|${b}` : `${b}|${a}`;
    link.curve = (pairs.get(key) ?? 1) > 1 ? 0.17 : 0;
  }
}

function seedPositions(nodes: GraphNode[]): void {
  const radius = 14 * Math.sqrt(Math.max(nodes.length, 1));
  const golden = Math.PI * (3 - Math.sqrt(5));
  let placed = 0;
  for (const node of nodes) {
    if (Number.isFinite(node.x) && Number.isFinite(node.y)) continue;
    const t = (placed + 0.5) / nodes.length;
    const angle = placed * golden;
    node.x = Math.cos(angle) * radius * Math.sqrt(t);
    node.y = Math.sin(angle) * radius * Math.sqrt(t);
    placed += 1;
  }
}

export function positionsOf(model: GraphModel): Map<string, NodePosition> {
  const out = new Map<string, NodePosition>();
  for (const node of model.nodes) {
    out.set(node.id, {
      x: node.x,
      y: node.y,
      vx: node.vx,
      vy: node.vy,
      fx: node.fx,
      fy: node.fy,
    });
  }
  return out;
}

export function positionsWithNewNodesNear(
  model: GraphModel,
  sourceId: string,
  addresses: Iterable<string>,
): Map<string, NodePosition> {
  const positions = positionsOf(model);
  const source = model.byId.get(sourceId);
  if (!source) return positions;

  const ids = [...new Set([...addresses].map((address) => address.toLowerCase()))]
    .filter((id) => !model.byId.has(id))
    .sort();
  const goldenAngle = Math.PI * (3 - Math.sqrt(5));
  const phase = stablePhase(sourceId);

  ids.forEach((id, index) => {
    const radius = 52 + 18 * Math.sqrt(index + 1);
    const angle = phase + index * goldenAngle;
    positions.set(id, {
      x: source.x + Math.cos(angle) * radius,
      y: source.y + Math.sin(angle) * radius,
      vx: 0,
      vy: 0,
    });
  });

  return positions;
}

function stablePhase(value: string): number {
  let hash = 2166136261;
  for (let index = 0; index < value.length; index += 1) {
    hash ^= value.charCodeAt(index);
    hash = Math.imul(hash, 16777619);
  }
  return ((hash >>> 0) / 4294967296) * Math.PI * 2;
}
