import { edgeTransfer } from '../api/edges';
import type { GraphEdge, RiskLevel, RiskMark, TaintInfo, TaintMethod, TraceDirectionFlow } from '../api/types';

const CATEGORY_TITLE: Record<string, string> = {
  unlabeled: 'No label',
  sanctioned_entity: 'Sanctioned',
  issuer_frozen: 'Frozen by the issuer',
  exchange: 'Exchange',
  p2p_exchange: 'P2P exchange',
  mixer: 'Mixer',
  bridge: 'Bridge',
  defi_protocol: 'DeFi',
  gambling: 'Gambling',
  merchant_services: 'Payment service',
  illicit: 'Illicit',
  scam: 'Scam',
  stolen_funds: 'Stolen funds',
  ransomware: 'Ransomware',
  darknet_market: 'Darknet market',
};

export const KNOWN_CATEGORIES = Object.keys(CATEGORY_TITLE).filter((slug) => slug !== 'unlabeled');

export function categoryTitle(slug: string): string {
  return CATEGORY_TITLE[slug] ?? slug.replace(/_/g, ' ');
}

export const RISK_TITLE: Record<RiskLevel, string> = {
  none: 'No risk',
  low: 'Low risk',
  medium: 'Medium risk',
  high: 'High risk',
  severe: 'Severe risk',
};

export const RISK_TONE: Record<RiskLevel, string> = {
  none: 'text-text-muted',
  low: 'text-good',
  medium: 'text-series-focus',
  high: 'text-critical',
  severe: 'text-critical font-semibold',
};

const DATED = new Set(['sanctioned_entity', 'issuer_frozen']);

export function listingMoment(mark: RiskMark, first: number | null, last: number | null): string | null {
  if (!DATED.has(mark.category)) return null;
  const now = mark.until === null;
  if (mark.since === null) return now ? 'Listed now; the list does not say since when' : 'No longer listed; the start date is unknown';
  if (first === null || last === null) return now ? 'Listed now' : 'No longer listed';
  if (mark.since > last) return now ? 'Listed only after these transfers' : 'Listed after these transfers, lifted since';
  if (mark.until !== null && mark.until <= first) return 'Lifted before these transfers';
  return now ? 'Listed at the time of the transfers and now' : 'Listed at the time of the transfers, lifted since';
}

export function assetsOf(edges: GraphEdge[]): Map<string, { symbol: string; decimals: number | null }> {
  const out = new Map<string, { symbol: string; decimals: number | null }>();
  for (const edge of edges) {
    const transfer = edgeTransfer(edge);
    if (transfer && !out.has(transfer.key.toLowerCase())) {
      out.set(transfer.key.toLowerCase(), { symbol: transfer.symbol, decimals: transfer.decimals });
    }
  }
  return out;
}

export function pathTo(taint: TaintInfo, seeds: string[], target: string, direction: TraceDirectionFlow): string[] {
  const next = new Map<string, string[]>();
  for (const flow of taint.flows) {
    if ((flow.direction ?? 'forward') !== direction) continue;
    const [near, far] = direction === 'forward' ? [flow.from, flow.to] : [flow.to, flow.from];
    const list = next.get(near.toLowerCase());
    if (list) list.push(far.toLowerCase());
    else next.set(near.toLowerCase(), [far.toLowerCase()]);
  }
  const goal = target.toLowerCase();
  const came = new Map<string, string | null>(seeds.map((seed) => [seed.toLowerCase(), null]));
  const queue = [...came.keys()];
  for (let index = 0; index < queue.length && !came.has(goal); index += 1) {
    for (const far of next.get(queue[index]) ?? []) {
      if (came.has(far)) continue;
      came.set(far, queue[index]);
      queue.push(far);
    }
  }
  const path: string[] = [];
  for (let at: string | null | undefined = came.has(goal) ? goal : null; at; at = came.get(at)) path.push(at);
  return path.length > 0 ? path.reverse() : [goal];
}

export const METHOD_TITLE: Record<TaintMethod, string> = { haircut: 'Pro rata', fifo: 'FIFO', poison: 'Poison' };

export function percent(bps: number): string {
  if (bps > 0 && bps < 1) return '<0.01%';
  return `${(bps / 100).toFixed(bps % 100 === 0 ? 0 : 2)}%`;
}

export function directionTitle(direction: 'forward' | 'backward'): string {
  return direction === 'forward' ? 'Where the funds went' : 'Where the funds came from';
}

export function shareBps(part: string, whole: string): number {
  const total = BigInt(whole);
  return total > 0n ? Number((BigInt(part) * 10_000n) / total) : 0;
}
