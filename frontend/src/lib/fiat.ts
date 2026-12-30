import { useCallback, useEffect, useMemo, useSyncExternalStore } from 'react';

import { ETH_ASSET, edgeTransfer } from '../api/edges';
import type { GraphEdge } from '../api/types';
import { fetchCurrencies, fetchValuations, type Currencies, type Quote, type ValuationItem, type ValueBasis } from '../api/valuations';
import { locale, t, useLanguage } from '../i18n';
import { readStored, writeStored } from './stored';

const VALUE_DECIMALS = 6;
const MICRO = 10n ** BigInt(VALUE_DECIMALS);
const CHUNK = 1500;
const PARALLEL = 3;
const GATHER_MS = 60;
const DEFAULT_CURRENCY = 'USD';
const RATE_RE = /^\d{1,12}(\.\d{1,12})?$/;

export interface FiatSettings {
  currency: string;
  basis: ValueBasis;
  customRate: string;
}

export type FiatEntry =
  | { state: 'pending' }
  | { state: 'valued'; value: bigint; low: boolean; quote: Quote | null }
  | { state: 'gap'; gap: string };

export interface FiatSum {
  total: bigint;
  valued: number;
  pending: number;
  low: number;
  missing: Map<string, { symbol: string; gap: string; count: number }>;
  quotes: Quote[];
}

interface Moved {
  id: string;
  key: string;
  symbol: string;
  item: ValuationItem;
}

export interface FiatBook {
  chain: number;
  settings: FiatSettings;
  entries: Map<string, FiatEntry>;
  queue: Map<string, ValuationItem>;
}

const PENDING: FiatEntry = { state: 'pending' };

const books = new Map<string, FiatBook>();
const moves = new WeakMap<GraphEdge, Moved | null>();
const listeners = new Set<() => void>();
let version = 0;
let chain: number | null = null;
let offered: Currencies | null = null;
let running = 0;
let timer: number | null = null;
let settings: FiatSettings = {
  currency: readStored('fiat.currency', DEFAULT_CURRENCY, (raw) => (typeof raw === 'string' && /^([A-Z]{3})?$/.test(raw) ? raw : undefined)),
  basis: readStored<ValueBasis>('fiat.basis', 'transaction', (raw) => (raw === 'now' || raw === 'transaction' ? raw : undefined)),
  customRate: readStored('fiat.custom-rate', '', (raw) => (typeof raw === 'string' && (raw === '' || validRate(raw)) ? raw : undefined)),
};

export function validRate(raw: string): boolean {
  return RATE_RE.test(raw) && /[1-9]/.test(raw);
}

function announce(): void {
  version += 1;
  listeners.forEach((listener) => listener());
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function fiatSettings(): FiatSettings {
  return settings;
}

export function setFiatSettings(next: Partial<FiatSettings>): void {
  const merged = { ...settings, ...next };
  if (next.currency !== undefined && next.currency !== settings.currency) merged.customRate = next.customRate ?? '';
  if (merged.currency === settings.currency && merged.basis === settings.basis && merged.customRate === settings.customRate) return;
  settings = merged;
  writeStored('fiat.currency', settings.currency);
  writeStored('fiat.basis', settings.basis);
  writeStored('fiat.custom-rate', settings.customRate);
  announce();
}

export function setFiatChain(next: number | null): void {
  chain = next;
}

export function loadCurrencies(): void {
  fetchCurrencies()
    .then((found) => { offered = found; })
    .catch(() => { offered = { enabled: false, max_items: 0, currencies: [] }; })
    .finally(announce);
}

function bookOf(chainId: number, wanted: FiatSettings): FiatBook {
  const key = [chainId, wanted.currency, wanted.basis, wanted.customRate].join('|');
  let book = books.get(key);
  if (!book) {
    book = { chain: chainId, settings: { ...wanted }, entries: new Map(), queue: new Map() };
    books.set(key, book);
  }
  return book;
}

export function fiatBook(wanted: FiatSettings): FiatBook | null {
  const known = offered?.enabled && offered.currencies.some((currency) => currency.code === wanted.currency);
  return chain !== null && known ? bookOf(chain, wanted) : null;
}

function movedOf(edge: GraphEdge): Moved | null {
  const cached = moves.get(edge);
  if (cached !== undefined) return cached;
  const transfer = edge.succeeded && edge.chain_id === undefined ? edgeTransfer(edge) : null;
  const moved = transfer
    ? {
        id: `${transfer.key}|${transfer.amount}|${transfer.native ? '' : transfer.decimals ?? '?'}|${edge.timestamp}`,
        key: transfer.key,
        symbol: transfer.symbol,
        item: {
          asset: transfer.key === ETH_ASSET ? 'native' : transfer.key,
          amount: transfer.amount.toString(),
          decimals: transfer.native ? null : transfer.decimals,
          timestamp: edge.timestamp,
        },
      }
    : null;
  moves.set(edge, moved);
  return moved;
}

export function valueOf(book: FiatBook | null, edge: GraphEdge): FiatEntry | null {
  const moved = book ? movedOf(edge) : null;
  return book && moved ? book.entries.get(moved.id) ?? PENDING : null;
}

export function requestValues(book: FiatBook, edges: Iterable<GraphEdge>): void {
  let added = false;
  for (const edge of edges) {
    const moved = movedOf(edge);
    if (!moved || book.entries.has(moved.id)) continue;
    book.entries.set(moved.id, PENDING);
    book.queue.set(moved.id, moved.item);
    added = true;
  }
  if (added && timer === null) timer = window.setTimeout(pump, GATHER_MS);
}

export function retryValues(book: FiatBook, edges: Iterable<GraphEdge>): void {
  const list = [...edges];
  for (const edge of list) {
    const moved = movedOf(edge);
    const entry = moved ? book.entries.get(moved.id) : undefined;
    if (moved && entry?.state === 'gap' && entry.gap === 'unavailable') book.entries.delete(moved.id);
  }
  requestValues(book, list);
  announce();
}

function pump(): void {
  timer = null;
  const active = fiatBook(settings);
  const waiting = [...books.values()].filter((book) => book.queue.size > 0).sort((a, b) => Number(b === active) - Number(a === active));
  for (const book of waiting) {
    while (running < PARALLEL && book.queue.size > 0) {
      const batch = [...book.queue.entries()].slice(0, CHUNK);
      for (const [id] of batch) book.queue.delete(id);
      running += 1;
      void ask(book, batch).finally(() => {
        running -= 1;
        announce();
        pump();
      });
    }
  }
}

async function ask(book: FiatBook, batch: Array<[string, ValuationItem]>): Promise<void> {
  try {
    const answer = await fetchValuations({
      chain: book.chain,
      currency: book.settings.currency,
      basis: book.settings.basis,
      custom_rate: book.settings.customRate || undefined,
      items: batch.map(([, item]) => item),
    });
    batch.forEach(([id], index) => {
      const item = answer.items[index];
      const value = item.value === null ? null : parseMicro(item.value);
      book.entries.set(id, value === null
        ? { state: 'gap', gap: item.gap ?? 'unavailable' }
        : { state: 'valued', value, low: item.low_confidence, quote: item.quote === null ? null : answer.quotes[item.quote] ?? null });
    });
  } catch {
    for (const [id] of batch) book.entries.set(id, { state: 'gap', gap: 'unavailable' });
  }
}

export async function settleValues(book: FiatBook, edges: GraphEdge[]): Promise<void> {
  retryValues(book, edges);
  const waiting = () => edges.some((edge) => valueOf(book, edge)?.state === 'pending');
  if (!waiting()) return;
  await new Promise<void>((resolve) => {
    const stop = subscribe(() => {
      if (waiting()) return;
      stop();
      resolve();
    });
  });
}

export function parseMicro(raw: string): bigint | null {
  const match = raw.match(/^(\d+)(?:\.(\d+))?$/);
  if (!match) return null;
  return BigInt(match[1]) * MICRO + BigInt((match[2] ?? '').padEnd(VALUE_DECIMALS, '0').slice(0, VALUE_DECIMALS));
}

export function sumValues(book: FiatBook, edges: Iterable<GraphEdge>, asset?: string): FiatSum {
  const sum: FiatSum = { total: 0n, valued: 0, pending: 0, low: 0, missing: new Map(), quotes: [] };
  const quotes = new Set<Quote>();
  for (const edge of edges) {
    const moved = movedOf(edge);
    if (!moved || (asset !== undefined && moved.key !== asset)) continue;
    const entry = book.entries.get(moved.id) ?? PENDING;
    if (entry.state === 'pending') {
      sum.pending += 1;
    } else if (entry.state === 'gap') {
      const known = sum.missing.get(moved.key);
      if (known) known.count += 1;
      else sum.missing.set(moved.key, { symbol: moved.symbol, gap: entry.gap, count: 1 });
    } else {
      if (entry.low) sum.low += 1;
      else {
        sum.total += entry.value;
        sum.valued += 1;
      }
      if (entry.quote) quotes.add(entry.quote);
    }
  }
  sum.quotes = [...quotes];
  return sum;
}

export function formatFiat(micro: bigint, currency: string): string {
  const negative = micro < 0n;
  const value = negative ? -micro : micro;
  const sign = negative ? '−' : '';
  if (value === 0n) return `0 ${currency}`;
  if (value < MICRO / 100n) return `${sign}<0.01 ${currency}`;
  const digits = value >= 1000n * MICRO ? 0 : 2;
  return `${sign}${(Number(value) / Number(MICRO)).toLocaleString(locale(), { minimumFractionDigits: digits, maximumFractionDigits: digits })} ${currency}`;
}

export const GAP_TEXT: Record<string, string> = {
  unsupported_chain: 'no prices for this chain',
  no_price: 'no price',
  unknown_decimals: 'token decimals unknown',
  no_rate: 'no exchange rate',
  unavailable: 'price source did not answer',
  too_large: 'amount too large',
};

export const SOURCE_TITLE: Record<string, string> = {
  defillama: 'DefiLlama',
  coingecko: 'CoinGecko',
  ecb: 'ECB',
  cbr: 'Bank of Russia',
  user: 'your rate',
  usd: 'USD',
};

export function sourceTitle(source: string): string {
  return SOURCE_TITLE[source] ?? source;
}

export function sumText(sum: FiatSum, currency: string): string | null {
  if (sum.valued === 0 && sum.low === 0 && sum.missing.size === 0) return sum.pending > 0 ? '≈ …' : null;
  const missing = sum.missing.size;
  const more = sum.pending > 0 ? ' …' : '';
  if (sum.valued === 0) {
    if (sum.low > 0) return t('low-confidence price');
    return missing > 0 ? t('no estimate') : null;
  }
  const total = `≈ ${formatFiat(sum.total, currency)}${more}`;
  return missing > 0 ? `${total} + ${t(missing === 1 ? '1 asset without a price' : `${missing} assets without a price`)}` : total;
}

function day(seconds: number): string {
  return new Date(seconds * 1000).toLocaleDateString(locale(), { year: 'numeric', month: 'short', day: '2-digit', timeZone: 'UTC' });
}

function moment(seconds: number): string {
  return `${new Date(seconds * 1000).toISOString().slice(0, 16).replace('T', ' ')} UTC`;
}

export function sumHint(sum: FiatSum, wanted: FiatSettings): string {
  const lines = [t(wanted.basis === 'now' ? 'Estimate at today\'s price, for display only.' : 'Estimate at the time of each transaction, for display only.')];
  if (sum.quotes.length === 1) {
    const [quote] = sum.quotes;
    lines.push(`${t('Price')}: ${quote.price_usd} USD · ${sourceTitle(quote.price_source)} · ${moment(quote.priced_at)}`);
    if (wanted.currency !== 'USD') {
      lines.push(`${t('Rate')}: 1 USD = ${quote.rate_per_usd} ${wanted.currency} · ${t(sourceTitle(quote.rate_source))} · ${day(quote.rate_published_at)}`);
    }
  } else if (sum.quotes.length > 1) {
    const from = sum.quotes.reduce((low, quote) => Math.min(low, quote.priced_at), Infinity);
    const to = sum.quotes.reduce((high, quote) => Math.max(high, quote.priced_at), 0);
    const names = (pick: (quote: Quote) => string) => [...new Set(sum.quotes.map(pick))].map((source) => t(sourceTitle(source))).join(', ');
    lines.push(`${t('Prices')}: ${names((quote) => quote.price_source)} · ${day(from)} – ${day(to)}`);
    if (wanted.currency !== 'USD') lines.push(`${t('Rates')}: ${names((quote) => quote.rate_source)}`);
  }
  if (sum.low > 0) lines.push(`${t('Low-confidence prices, left out of the total')}: ${sum.low}`);
  const missing = [...sum.missing.values()];
  for (const item of missing.slice(0, 6)) lines.push(`${item.symbol}: ${t(GAP_TEXT[item.gap] ?? item.gap)}`);
  if (missing.length > 6) lines.push(`+${missing.length - 6}`);
  if (sum.pending > 0) lines.push(`${t('Still loading')}: ${sum.pending}`);
  return lines.join('\n');
}

export interface Fiat {
  version: number;
  settings: FiatSettings;
  offered: Currencies | null;
  book: FiatBook | null;
}

export function useFiat(): Fiat {
  const seen = useSyncExternalStore(subscribe, () => version, () => version);
  useLanguage();
  return { version: seen, settings, offered, book: fiatBook(settings) };
}

export function useFiatRequest(chainId: number | null, edges: GraphEdge[]): void {
  const { book } = useFiat();
  useEffect(loadCurrencies, []);
  useEffect(() => {
    if (book && book.chain === chainId) requestValues(book, edges);
  }, [book, chainId, edges]);
}

export interface FiatFloor {
  value: string;
  currency: string;
}

export type FloorVerdict = 'below' | 'above' | 'unpriced';

export function parseFloor(raw: unknown): FiatFloor | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const { value, currency } = raw as Record<string, unknown>;
  return typeof value === 'string' && validRate(value) && typeof currency === 'string' && /^[A-Z]{3}$/.test(currency) ? { value, currency } : null;
}

export function useFiatFloor(chainId: number | null, edges: GraphEdge[], floor: FiatFloor | null): ((edge: GraphEdge) => FloorVerdict | null) | null {
  const { version: seen } = useFiat();
  const book = floor ? fiatBook({ currency: floor.currency, basis: 'transaction', customRate: '' }) : null;
  useEffect(() => {
    if (book && book.chain === chainId) requestValues(book, edges);
  }, [book, chainId, edges]);
  const least = floor ? parseMicro(floor.value) : null;
  const judge = useCallback((edge: GraphEdge): FloorVerdict | null => {
    void seen;
    if (!movedOf(edge) || least === null) return null;
    const entry = valueOf(book, edge);
    if (entry?.state !== 'valued' || entry.low) return 'unpriced';
    return entry.value < least ? 'below' : 'above';
  }, [book, least, seen]);
  return useMemo(() => (floor && least !== null ? judge : null), [floor, judge, least]);
}
