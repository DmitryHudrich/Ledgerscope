import type { GraphEdge, GraphNode, GraphResponse, SettledSwap, SwapParty } from '../api/types';
import { t } from '../i18n';
import { nativeDecimals, nativeSymbol } from './chain';
import { formatAmount, parseWei } from './format';

const SWAP_PREFIX = 'swap:';
const NATIVE = '0x0000000000000000000000000000000000000000';

export function swapNodeId(hash: string): string {
  return `${SWAP_PREFIX}${hash.toLowerCase()}`;
}

export function mergedSwapId(wallet: string): string {
  return `${SWAP_PREFIX}of:${wallet.toLowerCase()}`;
}

export function isSwapNode(id: string): boolean {
  return id.startsWith(SWAP_PREFIX);
}

export function swapSymbols(swap: SettledSwap): { paid: string; got: string } {
  return {
    paid: swap.token_in.toLowerCase() === NATIVE ? nativeSymbol() : swap.symbol_in,
    got: swap.token_out.toLowerCase() === NATIVE ? nativeSymbol() : swap.symbol_out,
  };
}

export function tokenSymbol(token: string, symbol: string): string {
  return token.toLowerCase() === NATIVE ? nativeSymbol() : symbol;
}

export function isOwnSwap(swap: SettledSwap): boolean {
  const payer = swap.payer.address.toLowerCase();
  return [...swap.received, ...(swap.extras ?? [])].every(({ recipient }) => recipient.address.toLowerCase() === payer);
}

function pairLabel(swaps: SettledSwap[]): string {
  const pairs = new Set(swaps.map((swap) => {
    const { paid, got } = swapSymbols(swap);
    return `${paid} → ${got}`;
  }));
  const [first] = pairs;
  if (swaps.length === 1) return first;
  return pairs.size === 1 ? `${first} ×${swaps.length}` : `${t('Swaps')} ×${swaps.length}`;
}

function keptAside(edge: GraphEdge, payer: string): boolean {
  if (edge.kind === 'contract_deployment') return true;
  if (edge.kind === 'contract_interaction' && edge.action.kind === 'approval') return true;
  return edge.kind === 'contract_interaction' && edge.action.kind === 'other' && edge.interactor.toLowerCase() !== payer;
}

export function foldSwaps(response: GraphResponse, merge = false): GraphResponse {
  if (!Array.isArray(response.swaps) || response.swaps.length === 0) return response;
  const present = new Set(response.edges.map((edge) => edge.tx_hash.toLowerCase()));
  const folded = new Map<string, SettledSwap>();
  for (const swap of response.swaps) {
    const hash = swap.tx_hash.toLowerCase();
    if (present.has(hash) && swap.received.length > 0) folded.set(hash, swap);
  }
  if (folded.size === 0) return response;

  const nodes = new Map<string, GraphNode>(response.nodes.map((node) => [node.address.toLowerCase(), node]));
  const meet = (party: SwapParty, depth: number) => {
    const id = party.address.toLowerCase();
    if (!nodes.has(id)) nodes.set(id, { address: party.address, labels: party.labels, depth, root: false, expanded: false });
  };
  const edges = response.edges.filter((edge) => {
    const swap = folded.get(edge.tx_hash.toLowerCase());
    return !swap || keptAside(edge, swap.payer.address.toLowerCase());
  });
  const own = new Map<string, SettledSwap[]>();
  if (merge) {
    for (const swap of folded.values()) {
      if (!isOwnSwap(swap)) continue;
      const wallet = swap.payer.address.toLowerCase();
      own.set(wallet, [...(own.get(wallet) ?? []), swap]);
    }
  }
  for (const swap of folded.values()) {
    const wallet = swap.payer.address.toLowerCase();
    const mine = isOwnSwap(swap) ? own.get(wallet) ?? [] : [];
    const together = mine.length > 1 ? mine : [swap];
    const id = mine.length > 1 ? mergedSwapId(wallet) : swapNodeId(swap.tx_hash);
    const depth = nodes.get(swap.payer.address.toLowerCase())?.depth ?? 0;
    meet(swap.payer, depth);
    if (!nodes.has(id)) nodes.set(id, { address: id, labels: [{ value: pairLabel(together), source: t('swap') }], depth, root: false, expanded: false });
    const leg = { kind: 'swap_leg' as const, tx_hash: swap.tx_hash, block_number: swap.block_number, timestamp: swap.timestamp, succeeded: true, swap };
    edges.push({ ...leg, from: swap.payer.address, to: id, token: swap.token_in, symbol: swap.symbol_in, decimals: swap.decimals_in, amount: swap.amount_in });
    for (const { recipient, amount } of swap.received) {
      meet(recipient, depth + 1);
      edges.push({ ...leg, from: id, to: recipient.address, token: swap.token_out, symbol: swap.symbol_out, decimals: swap.decimals_out, amount });
    }
    for (const { recipient, token, symbol, decimals, amount } of swap.extras ?? []) {
      meet(recipient, depth + 1);
      edges.push({ ...leg, from: id, to: recipient.address, token, symbol, decimals, amount });
    }
  }
  return { ...response, nodes: [...nodes.values()], edges };
}

export function swapAmount(raw: string | bigint, token: string, symbol: string, decimals: number | null): string {
  const native = token.toLowerCase() === NATIVE;
  return formatAmount(typeof raw === 'bigint' ? raw : parseWei(raw), native ? nativeDecimals() : decimals, native ? nativeSymbol() : symbol);
}

export function swapsOf(links: Iterable<{ txs: GraphEdge[] }> | undefined): SettledSwap[] {
  const found = new Map<string, SettledSwap>();
  for (const link of links ?? []) {
    for (const edge of link.txs) if (edge.kind === 'swap_leg') found.set(edge.tx_hash.toLowerCase(), edge.swap);
  }
  return [...found.values()].sort((a, b) => a.timestamp - b.timestamp || a.block_number - b.block_number);
}

export interface SwapTotal {
  key: string;
  paid: string;
  got: string;
  count: number;
}

export function swapTotals(swaps: SettledSwap[]): SwapTotal[] {
  const pairs = new Map<string, { sample: SettledSwap; paid: bigint; got: bigint; count: number }>();
  for (const swap of swaps) {
    const key = `${swap.token_in}>${swap.token_out}`.toLowerCase();
    const pair = pairs.get(key) ?? { sample: swap, paid: 0n, got: 0n, count: 0 };
    pair.paid += parseWei(swap.amount_in);
    for (const { amount } of swap.received) pair.got += parseWei(amount);
    pair.count += 1;
    pairs.set(key, pair);
  }
  return [...pairs]
    .sort((a, b) => b[1].count - a[1].count)
    .map(([key, { sample, paid, got, count }]) => ({
      key,
      paid: swapAmount(paid, sample.token_in, sample.symbol_in, sample.decimals_in),
      got: swapAmount(got, sample.token_out, sample.symbol_out, sample.decimals_out),
      count,
    }));
}

export type LegRole = 'gave' | 'got' | 'also got';

export interface LegLabel {
  role: LegRole;
  amount: string;
}

export function legLabels(txs: readonly GraphEdge[]): LegLabel[] {
  const sums = new Map<string, { role: LegRole; token: string; symbol: string; decimals: number | null; amount: bigint }>();
  for (const edge of txs) {
    if (edge.kind !== 'swap_leg') continue;
    const token = edge.token.toLowerCase();
    const role: LegRole = isSwapNode(edge.to) ? 'gave' : token === edge.swap.token_out.toLowerCase() ? 'got' : 'also got';
    const key = `${role}|${token}`;
    const sum = sums.get(key) ?? { role, token, symbol: edge.symbol, decimals: edge.decimals, amount: 0n };
    sum.amount += parseWei(edge.amount);
    sums.set(key, sum);
  }
  return [...sums.values()].map(({ role, token, symbol, decimals, amount }) => ({ role, amount: swapAmount(amount, token, symbol, decimals) }));
}
