import type { ContractAction, GraphEdge } from './types';
import { formatAmount, parseWei } from '../lib/format';
import { nativeDecimals, nativeOf, nativeSymbol } from '../lib/chain';
import { remotePlace } from '../lib/place';

export const ETH_ASSET = 'ETH';

export type EdgeFlavor = 'native' | 'token' | 'swap' | 'approval' | 'wrap' | 'crossing' | 'call' | 'deployment' | 'system' | 'protocol';

const NATIVE_ADDRESS = '0x0000000000000000000000000000000000000000';

export interface Endpoints {
  from: string;
  to: string;
}

export interface EdgeTransfer {
  key: string;
  symbol: string;
  decimals: number | null;
  native: boolean;
  amount: bigint;
}

type Wrapping = Extract<ContractAction, { kind: 'wrap' | 'unwrap' }>;

function isWrapping(action: ContractAction): action is Wrapping {
  return action.kind === 'wrap' || action.kind === 'unwrap';
}

export function edgeFlavor(edge: GraphEdge): EdgeFlavor {
  switch (edge.kind) {
    case 'native_transfer':
      return 'native';
    case 'asset_transfer':
      return 'token';
    case 'system_action':
      return 'system';
    case 'contract_deployment':
      return 'deployment';
    case 'protocol':
      return 'protocol';
    case 'swap_leg':
      return 'swap';
    case 'crossing':
      return 'crossing';
    case 'contract_interaction':
      if (edge.action.kind === 'swap' || edge.action.kind === 'approval') return edge.action.kind;
      if (isWrapping(edge.action)) return 'wrap';
      return edge.action.kind === 'erc20_transfer' ? 'token' : 'call';
  }
}

export function edgeEndpoints(edge: GraphEdge): Endpoints | null {
  switch (edge.kind) {
    case 'native_transfer':
    case 'asset_transfer':
    case 'swap_leg':
    case 'crossing':
      return { from: edge.from, to: edge.to };
    case 'system_action':
      return edge.to ? { from: edge.from, to: edge.to } : null;
    case 'contract_deployment':
      return { from: edge.deployer, to: edge.contract_address };
    case 'contract_interaction':
      if (edge.action.kind === 'swap') return { from: edge.interactor, to: edge.action.pool };
      if (edge.action.kind === 'approval') return { from: edge.action.owner, to: edge.action.spender };
      if (edge.action.kind === 'wrap') return { from: edge.action.holder, to: edge.action.token };
      if (edge.action.kind === 'unwrap') return { from: edge.action.token, to: edge.action.holder };
      return edge.action.kind === 'erc20_transfer'
        ? { from: edge.action.from, to: edge.action.to }
        : { from: edge.interactor, to: edge.contract_address };
    case 'protocol':
      return null;
  }
}

export function edgeTransfer(edge: GraphEdge): EdgeTransfer | null {
  if (edge.kind === 'native_transfer') {
    if (edge.chain_id !== undefined) {
      const { symbol, decimals } = nativeOf(edge.chain_id);
      return { key: remotePlace(edge.chain_id, 'native'), symbol, decimals, native: false, amount: parseWei(edge.amount) };
    }
    return {
      key: ETH_ASSET,
      symbol: nativeSymbol(),
      decimals: nativeDecimals(),
      native: true,
      amount: parseWei(edge.amount),
    };
  }
  if (edge.kind === 'crossing') {
    return {
      key: edge.token === null ? ETH_ASSET : edge.token.toLowerCase(),
      symbol: edge.symbol,
      decimals: edge.decimals,
      native: edge.token === null,
      amount: parseWei(edge.amount),
    };
  }
  if (edge.kind === 'swap_leg') return swapSide(edge.token, edge.symbol, edge.decimals, edge.amount);
  if (edge.kind === 'asset_transfer') {
    return {
      key: edge.chain_id !== undefined ? `asset:${remotePlace(edge.chain_id, edge.asset_id)}` : `asset:${edge.asset_id}`,
      symbol: edge.symbol,
      decimals: edge.decimals,
      native: false,
      amount: parseWei(edge.amount),
    };
  }
  if (edge.kind === 'contract_interaction' && edge.action.kind === 'erc20_transfer') {
    return {
      key: edge.action.token.toLowerCase(),
      symbol: edge.action.token_name,
      decimals: edge.action.decimals,
      native: false,
      amount: parseWei(edge.action.amount),
    };
  }
  return null;
}

export interface SwapSide {
  key: string;
  symbol: string;
  decimals: number | null;
  native: boolean;
  amount: bigint;
}

export interface EdgeSwap {
  protocol: string;
  fee: string | null;
  pool: string;
  poolId: string | null;
  router: string;
  tokenIn: SwapSide;
  tokenOut: SwapSide;
}

function swapSide(token: string, symbol: string, decimals: number | null, amount: string): SwapSide {
  const native = token.toLowerCase() === NATIVE_ADDRESS;
  return {
    key: native ? ETH_ASSET : token.toLowerCase(),
    symbol: native ? nativeSymbol() : symbol,
    decimals: native ? nativeDecimals() : decimals,
    native,
    amount: parseWei(amount),
  };
}

function feeLabel(fee: number | null): string | null {
  return fee === null ? null : `${fee / 10000}%`;
}

export function edgeSwap(edge: GraphEdge): EdgeSwap | null {
  if (edge.kind !== 'contract_interaction' || edge.action.kind !== 'swap') return null;
  const action = edge.action;
  return {
    protocol: action.protocol,
    fee: feeLabel(action.fee),
    pool: action.pool,
    poolId: action.pool_id,
    router: edge.contract_address,
    tokenIn: swapSide(action.token_in, action.symbol_in, action.decimals_in, action.amount_in),
    tokenOut: swapSide(action.token_out, action.symbol_out, action.decimals_out, action.amount_out),
  };
}

export function swapAmounts(swap: EdgeSwap): string {
  const { tokenIn, tokenOut } = swap;
  return `${formatAmount(tokenIn.amount, tokenIn.decimals, tokenIn.symbol)} → ${formatAmount(tokenOut.amount, tokenOut.decimals, tokenOut.symbol)}`;
}

export function swapSummary(swap: EdgeSwap): string {
  return [swapAmounts(swap), swap.protocol, swap.fee].filter((part) => part !== null).join(' · ');
}

export function isTransferEdge(edge: GraphEdge): boolean {
  const flavor = edgeFlavor(edge);
  return flavor === 'native' || flavor === 'token';
}

export function edgeWei(edge: GraphEdge): bigint {
  if (edge.kind === 'crossing' && edge.succeeded && edge.token === null) return parseWei(edge.amount);
  if (!edge.succeeded || edge.kind !== 'native_transfer' || edge.chain_id !== undefined) return 0n;
  return parseWei(edge.amount);
}

export function contractAddressesOf(edge: GraphEdge): string[] {
  switch (edge.kind) {
    case 'contract_deployment':
      return [edge.contract_address];
    case 'contract_interaction':
      if (edge.action.kind === 'swap') {
        return [
          edge.contract_address,
          edge.action.pool,
          edge.action.token_in,
          edge.action.token_out,
        ].filter((address) => address.toLowerCase() !== NATIVE_ADDRESS);
      }
      return edge.action.kind === 'erc20_transfer' || edge.action.kind === 'approval' || isWrapping(edge.action)
        ? [edge.contract_address, edge.action.token]
        : [edge.contract_address];
    case 'native_transfer':
      return edge.inner ? [edge.from] : [];
    case 'swap_leg':
      return [edge.swap.payer, ...edge.swap.received.map((item) => item.recipient), ...(edge.swap.extras ?? []).map((item) => item.recipient)]
        .filter((party) => party.contract)
        .map((party) => party.address);
    default:
      return [];
  }
}

function nativeFor(edge: GraphEdge): string {
  return edge.chain_id !== undefined ? nativeOf(edge.chain_id).symbol : nativeSymbol();
}

export function edgeLabel(edge: GraphEdge): string {
  switch (edge.kind) {
    case 'native_transfer':
      return edge.inner ? `Internal ${nativeFor(edge)} transfer` : `${nativeFor(edge)} transfer`;
    case 'asset_transfer':
      return `${edge.symbol} transfer`;
    case 'system_action':
      return systemTitle(edge.action);
    case 'contract_deployment':
      return 'Contract creation';
    case 'protocol':
      return 'protocol';
    case 'swap_leg':
      return 'swap';
    case 'crossing':
      return 'Transfer through a bridge';
    case 'contract_interaction':
      if (edge.action.kind === 'approval') return approvalTitle(edge.action);
      if (edge.action.kind === 'wrap') return `Wrapping ${nativeFor(edge)} (contract event)`;
      if (edge.action.kind === 'unwrap') return `Unwrapping ${nativeFor(edge)} (contract event)`;
      if (edge.action.kind === 'swap') return `${edge.action.protocol} swap`;
      return edge.action.kind === 'erc20_transfer'
        ? `${edge.action.token_name} transfer`
        : 'Contract call';
  }
}

const SYSTEM_TITLES: Record<string, string> = {
  'DelegateResource/ENERGY': 'Energy rental',
  'UnDelegateResource/ENERGY': 'Energy return',
  'DelegateResource/BANDWIDTH': 'Bandwidth rental',
  'UnDelegateResource/BANDWIDTH': 'Bandwidth return',
  DelegateResource: 'Resource rental',
  UnDelegateResource: 'Resource return',
};

function systemTitle(action: string): string {
  return SYSTEM_TITLES[action] ?? humanizeAction(action);
}

type Approval = Extract<ContractAction, { kind: 'approval' }>;

function approvalTitle(action: Approval): string {
  if (parseWei(action.amount) === 0n) return 'Approval revoked';
  return action.unlimited ? 'Approval without a limit' : 'Approval to spend';
}

export interface LinkAct {
  key: string;
  flavor: EdgeFlavor;
  title: string;
  detail: string | null;
  count: number;
  failed: number;
}

function actOf(edge: GraphEdge): Omit<LinkAct, 'key' | 'count' | 'failed'> | null {
  const flavor = edgeFlavor(edge);
  const title = edgeLabel(edge);
  if (edge.kind === 'contract_interaction' && edge.action.kind === 'approval') {
    const { action } = edge;
    const limited = !action.unlimited && parseWei(action.amount) > 0n;
    return { flavor, title, detail: limited ? formatAmount(parseWei(action.amount), action.decimals, action.token_name) : action.token_name };
  }
  if (edge.kind === 'contract_interaction' && isWrapping(edge.action)) {
    const { action } = edge;
    return { flavor, title, detail: formatAmount(parseWei(action.amount), action.decimals ?? nativeDecimals(), action.token_name) };
  }
  if (edge.kind === 'contract_interaction' && edge.action.kind === 'other') {
    return { flavor, title, detail: edge.action.method ?? edge.action.selector ?? null };
  }
  if (edge.kind === 'system_action' || edge.kind === 'contract_deployment') return { flavor, title, detail: null };
  if (edge.succeeded) return null;
  const transfer = edgeTransfer(edge);
  return { flavor, title: 'Transfer', detail: transfer ? formatAmount(transfer.amount, transfer.decimals, transfer.symbol) : null };
}

export function linkActs(edges: readonly GraphEdge[]): LinkAct[] {
  const acts = new Map<string, LinkAct>();
  for (const edge of edges) {
    const act = actOf(edge);
    if (!act) continue;
    const key = `${act.title}|${act.detail ?? ''}`;
    const known = acts.get(key) ?? { ...act, key, count: 0, failed: 0 };
    known.count += 1;
    if (!edge.succeeded) known.failed += 1;
    acts.set(key, known);
  }
  return [...acts.values()].sort((a, b) => b.count - a.count);
}

function humanizeAction(action: string): string {
  const words = action.replace(/([a-z0-9])([A-Z])/g, '$1 $2').toLowerCase();
  return words.charAt(0).toUpperCase() + words.slice(1);
}
