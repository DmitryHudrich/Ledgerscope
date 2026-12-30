import { edgeLabel } from '../../api/edges';
import type { NativeAmount, NativeLink, NativeOrigin, NativeTransaction } from '../../api/native';
import type { GraphEdge } from '../../api/types';
import { formatUnits, parseWei, shortAddress } from '../../lib/format';
import { native } from './fields';

export interface TokenInfo {
  name: string;
  decimals: number | null;
}

export type Tokens = ReadonlyMap<string, TokenInfo>;

const UNLIMITED = 1n << 255n;

export function tokensOf(edges: Iterable<GraphEdge>): Tokens {
  const found = new Map<string, TokenInfo>();
  for (const edge of edges) {
    if (edge.kind !== 'contract_interaction') continue;
    if (edge.action.kind !== 'erc20_transfer' && edge.action.kind !== 'approval') continue;
    found.set(edge.action.token.toLowerCase(), { name: edge.action.token_name, decimals: edge.action.decimals });
  }
  return found;
}

function tokenInfo(amount: NativeAmount, tokens: Tokens): TokenInfo {
  const id = amount.asset.id ?? '';
  const known = tokens.get(id) ?? { name: shortAddress(id), decimals: null };
  return amount.item === null ? known : { name: `${known.name} #${amount.item}`, decimals: 0 };
}

export function amountText(amount: NativeAmount, tokens: Tokens): string {
  const value = parseWei(amount.amount);
  if (amount.asset.kind === 'native') return native(value);
  if (amount.asset.kind === 'issued') return `${value} TRC10 ${amount.asset.id ?? '?'}`;
  const token = tokenInfo(amount, tokens);
  return `${formatUnits(value, token.decimals)} ${token.name}`;
}

function actionOf(link: NativeLink): string {
  if (link.detail.kind === 'tron_contract') {
    const name = link.detail.contract.replace(/Contract$/, '');
    return /^(Un)?DelegateResource$/.test(name) && link.detail.resource ? `${name}/${link.detail.resource}` : name;
  }
  if (link.detail.kind === 'tron_inner_call') return link.detail.note?.text ?? 'Operation';
  return 'Operation';
}

export function linkEdge(tx: NativeTransaction, link: NativeLink, tokens: Tokens): GraphEdge | null {
  const from = link.from ?? link.to;
  const to = link.to ?? link.from;
  if (!from || !to) return null;
  const meta = { tx_hash: tx.tx_hash, block_number: tx.block_number, timestamp: tx.timestamp ?? 0, succeeded: link.outcome !== 'undone' };
  const { amount } = link;
  if (link.kind === 'operation') return { ...meta, kind: 'system_action', action: actionOf(link), from, to, amount: amount?.amount ?? '0' };
  if (link.kind === 'creation') return { ...meta, kind: 'contract_deployment', deployer: from, contract_address: to };
  if (!amount) return { ...meta, kind: 'contract_interaction', interactor: from, contract_address: to, action: { kind: 'other' } };
  if (amount.asset.kind === 'native') {
    return { ...meta, kind: 'native_transfer', from, to, amount: amount.amount, inner: link.origin.part === 'inner_call' };
  }
  if (amount.asset.kind === 'issued') {
    const id = amount.asset.id ?? '?';
    return { ...meta, kind: 'asset_transfer', asset_id: id, symbol: `TRC10 ${id}`, decimals: 0, from, to, amount: amount.amount };
  }
  const token = amount.asset.id ?? '';
  const { name, decimals } = tokenInfo(amount, tokens);
  const action = link.kind === 'approval'
    ? { kind: 'approval' as const, token, owner: from, spender: to, amount: amount.amount, unlimited: amount.item === null && parseWei(amount.amount) >= UNLIMITED, token_name: name, decimals }
    : { kind: 'erc20_transfer' as const, token, from, to, amount: amount.amount, token_name: name, decimals };
  return { ...meta, kind: 'contract_interaction', interactor: from, contract_address: token, action };
}

export function linkTitle(tx: NativeTransaction, link: NativeLink, tokens: Tokens): string {
  if (link.kind === 'operation' || link.kind === 'approval') {
    const edge = linkEdge(tx, link, tokens);
    if (edge) return edgeLabel(edge);
  }
  const inner = link.origin.part === 'inner_call';
  switch (link.kind) {
    case 'call':
      return inner ? 'Internal call' : 'Contract call';
    case 'creation':
      return 'Contract creation';
    case 'transfer':
      if (link.amount?.asset.kind === 'token') return 'Token transfer';
      if (link.amount?.asset.kind === 'issued') return 'Asset transfer';
      return inner ? 'Internal transfer' : 'Native transfer';
    default:
      return 'Operation';
  }
}

export function originText(origin: NativeOrigin): string {
  const number = origin.index === null ? '' : ` #${origin.index}`;
  switch (origin.part) {
    case 'log':
      return `event log${number}`;
    case 'inner_call':
      return `internal call${number}`;
    case 'receipt':
      return 'receipt field';
    case 'transaction':
      return 'transaction field';
  }
}
