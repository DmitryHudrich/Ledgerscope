import { call, failure } from './client';
import type { NativeTransaction } from './native';

export interface Backfill {
  chain_id: number;
  running: boolean;
  from_block: number;
  to_block: number;
  done: number;
  total: number;
  failed: number;
  traces: boolean;
  note: string | null;
  problem: string | null;
  dataset_available: boolean;
  traces_available: boolean;
  dataset_traces_available: boolean;
}

export interface RawTransaction {
  block_number: number;
  tx: unknown;
  receipt: unknown;
  header: unknown;
  trace: unknown;
  native: NativeTransaction;
}

function chainQuery(chainId: number): string {
  return `chain=${chainId}`;
}

export async function fetchBackfill(chainId: number, signal?: AbortSignal): Promise<Backfill> {
  const response = await call(`/raw/backfill?${chainQuery(chainId)}`, { method: 'GET' }, signal);
  if (!response.ok) throw await failure(response);
  return (await response.json()) as Backfill;
}

export async function startBackfill(chainId: number, from: number, to: number, traces: boolean, dataset: boolean): Promise<Backfill> {
  const response = await call('/raw/backfill', {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ chain: String(chainId), from_block: from, to_block: to, traces, dataset }),
  });
  if (!response.ok) throw await failure(response);
  return (await response.json()) as Backfill;
}

export async function startBlockBackfill(chainId: number, blocks: number[]): Promise<Backfill> {
  const response = await call('/raw/backfill', {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ chain: String(chainId), blocks }),
  });
  if (!response.ok) throw await failure(response);
  return (await response.json()) as Backfill;
}

export async function fetchMissingRaw(chainId: number, hashes: string[], signal?: AbortSignal): Promise<string[]> {
  const response = await call('/raw/missing', {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ chain: String(chainId), hashes }),
  }, signal);
  if (!response.ok) throw await failure(response);
  return ((await response.json()) as { missing: string[] }).missing;
}

export async function cancelBackfill(chainId: number): Promise<void> {
  const response = await call(`/raw/backfill?${chainQuery(chainId)}`, { method: 'DELETE' });
  if (!response.ok) throw await failure(response);
}

export async function fetchRawTransaction(
  chainId: number,
  txHash: string,
  block: number,
  signal?: AbortSignal,
): Promise<RawTransaction> {
  const response = await call(
    `/raw/transactions/${encodeURIComponent(txHash)}?${chainQuery(chainId)}&block=${block}`,
    { method: 'GET' },
    signal,
  );
  if (!response.ok) throw await failure(response);
  return (await response.json()) as RawTransaction;
}

export interface RawRow {
  block_number: number;
  tx_index: number;
  tx_hash: string;
  timestamp: number;
  tx: unknown;
  receipt: unknown;
  native: NativeTransaction | null;
}

export interface RawPage {
  total: number;
  stored_blocks: number;
  rows: RawRow[];
}

export interface RawPageQuery {
  fromBlock: string;
  toBlock: string;
  address: string;
  hashes: string[] | null;
  limit: number;
  offset: number;
  native?: boolean;
}

export async function fetchRawPage(chainId: number, query: RawPageQuery, signal?: AbortSignal): Promise<RawPage> {
  const response = await call('/raw/transactions', {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({
      chain: String(chainId),
      from_block: query.fromBlock ? Number(query.fromBlock) : undefined,
      to_block: query.toBlock ? Number(query.toBlock) : undefined,
      address: query.address || undefined,
      hashes: query.hashes ?? undefined,
      limit: query.limit,
      offset: query.offset,
      native: query.native,
    }),
  }, signal);
  if (!response.ok) throw await failure(response);
  return (await response.json()) as RawPage;
}

export interface NodeCapability {
  name: string;
  checked: boolean;
  served: boolean;
  from_block: number | null;
}

export interface NodeData {
  node: string;
  checked_at: number;
  head: number;
  capabilities: NodeCapability[];
}

export interface NodeSurvey {
  running: boolean;
  done: number;
  total: number;
  nodes: NodeData[];
}

export async function fetchNodeData(chainId: number, signal?: AbortSignal): Promise<NodeSurvey> {
  const response = await call(`/raw/nodes?${chainQuery(chainId)}`, { method: 'GET' }, signal);
  if (!response.ok) throw await failure(response);
  return (await response.json()) as NodeSurvey;
}

export async function surveyNodes(chainId: number): Promise<NodeSurvey> {
  const response = await call(`/raw/nodes?${chainQuery(chainId)}`, { method: 'POST' });
  if (!response.ok) throw await failure(response);
  return (await response.json()) as NodeSurvey;
}

export interface BlockSpan {
  from: number;
  to: number;
}

export interface StoredCoverage {
  head: number | null;
  indexed: BlockSpan[];
  raw: BlockSpan[];
  traces: BlockSpan[];
}

export async function fetchStoredCoverage(chainId: number, signal?: AbortSignal): Promise<StoredCoverage> {
  const response = await call(`/raw/coverage?${chainQuery(chainId)}`, { method: 'GET' }, signal);
  if (!response.ok) throw await failure(response);
  return (await response.json()) as StoredCoverage;
}
