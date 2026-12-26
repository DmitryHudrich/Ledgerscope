import { get, post, remove } from './account';
import type { AddressMarks, RiskRule, RuleSet } from './types';

export interface RiskFeed {
  name: string;
  edition: string;
  entries: number;
  refreshed_at: string | null;
  error: string | null;
}

export interface Watch {
  id: string;
  chain_id: number;
  address: string;
  note: string;
  created_at: string;
  checked_at: string | null;
  error: string | null;
}

export type WatchKind = 'moved_out' | 'moved_in' | 'reached_service' | 'listed';

export interface WatchEvent {
  id: string;
  watch_id: string;
  kind: WatchKind;
  tx_hash: string | null;
  counterparty: string | null;
  amount: string | null;
  symbol: string;
  decimals: number | null;
  category: string | null;
  note: string;
  source: { kind: string; name: string; version: number };
  at: string;
}

export interface CrossingSide {
  chain_id: number;
  tx_hash: string;
  side: 'departure' | 'arrival';
  contract: string;
  party: string | null;
  amount: string | null;
}

export interface Crossing {
  protocol: 'layerzero_oft' | 'debridge_dln';
  id: string;
  here: CrossingSide;
  peer_chain: number | null;
  peer_foreign: number | null;
  status: 'linked' | 'not_found' | 'chain_not_served' | 'failed';
  there: CrossingSide | null;
  source: { kind: string; name: string; version: number };
}

const place = (caseId: string | null) => (caseId ? `/cases/${caseId}/watches` : '/watches');

export const riskApi = {
  lookup: (chain: number, addresses: string[]) => post<AddressMarks[]>('/risk/lookup', { chain, addresses }),
  feeds: () => get<RiskFeed[]>('/risk/feeds'),
  ruleSets: () => get<RuleSet[]>('/risk/rule-sets'),
  saveRules: (team: string | null, name: string, rules: RiskRule[]) =>
    post<RuleSet>(team ? `/teams/${team}/risk-rules` : '/risk/rule-sets', { name, rules }),
  crossings: (chain: number, txHash: string, timestamp: number) =>
    get<Crossing[]>(`/bridges/crossings?${new URLSearchParams({ chain: String(chain), tx_hash: txHash, timestamp: String(timestamp) })}`),
  watches: (caseId: string | null) => get<Watch[]>(place(caseId)),
  watchEvents: (caseId: string | null) => get<WatchEvent[]>(`${place(caseId)}/events`),
  watch: (caseId: string | null, chain: number, addresses: string[], note: string) =>
    post<{ added: number }>(place(caseId), { chain, addresses, note }),
  unwatch: (caseId: string | null, id: string) => remove(`${place(caseId)}/${id}`),
};
