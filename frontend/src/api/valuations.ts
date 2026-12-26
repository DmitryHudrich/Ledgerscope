import { call, failure } from './client';

export type ValueBasis = 'transaction' | 'now';

export interface CurrencyInfo {
  code: string;
  source: string;
}

export interface Currencies {
  enabled: boolean;
  max_items: number;
  currencies: CurrencyInfo[];
}

export interface Quote {
  asset: string;
  price_usd: string;
  priced_at: number;
  price_source: string;
  confidence_bps: number | null;
  rate_per_usd: string;
  rate_published_at: number;
  rate_source: string;
}

export interface ValuationItem {
  asset: string;
  amount: string;
  decimals: number | null;
  timestamp: number;
}

export interface Valuation {
  value: string | null;
  quote: number | null;
  low_confidence: boolean;
  gap: string | null;
}

export interface Valuations {
  currency: string;
  chain_id: number;
  items: Valuation[];
  quotes: Quote[];
}

export interface ValuationRequest {
  chain: number;
  currency: string;
  basis: ValueBasis;
  custom_rate?: string;
  items: ValuationItem[];
}

export async function fetchCurrencies(): Promise<Currencies> {
  const response = await call('/valuations/currencies', { method: 'GET' });
  if (!response.ok) throw await failure(response);
  return (await response.json()) as Currencies;
}

export async function fetchValuations(request: ValuationRequest): Promise<Valuations> {
  const response = await call('/valuations', {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify(request),
  });
  if (!response.ok) throw await failure(response);
  const body = (await response.json()) as Valuations;
  if (!Array.isArray(body?.items) || body.items.length !== request.items.length || !Array.isArray(body.quotes)) {
    throw new Error('Malformed response: expected one valuation per item.');
  }
  return body;
}
