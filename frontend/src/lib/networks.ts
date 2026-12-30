import type { ChainInfo, GraphRoot } from '../api/types';
import { parseAddressInput } from './chain';
import { placeOf, remotePlace } from './place';

const TRON_BASE58_RE = /^T[1-9A-HJ-NP-Za-km-z]{33}$/;

export interface NetworkRoots {
  home: GraphRoot[];
  away: Map<number, GraphRoot[]>;
}

export function splitRoots(roots: readonly GraphRoot[], home: number): NetworkRoots {
  const own: GraphRoot[] = [];
  const away = new Map<number, GraphRoot[]>();
  for (const root of roots) {
    const { chain, address } = placeOf(root.address);
    if (chain === null || chain === home) own.push({ ...root, address });
    else away.set(chain, [...away.get(chain) ?? [], { ...root, address }]);
  }
  return { home: own, away };
}

export function rehomeRoots(roots: readonly GraphRoot[], home: number): GraphRoot[] {
  const out = new Map<string, GraphRoot>();
  for (const root of roots) {
    const place = placeOf(root.address);
    const address = place.chain === home ? place.address : root.address;
    out.set(address, { ...root, address });
  }
  return [...out.values()];
}

export function addressesOn(raw: string, chains: readonly ChainInfo[], home: number | null, picked: number | null): { addresses: string[]; invalid: string[] } {
  const chosen = chains.find((chain) => chain.chain_id === picked);
  const tron = chains.find((chain) => chain.family === 'tron' && chain.network === 'mainnet');
  const addresses = new Set<string>();
  const invalid = new Set<string>();
  for (const token of raw.split(/[\s,;]+/)) {
    if (!token) continue;
    const parsed = parseAddressInput(token);
    if (parsed === null) {
      invalid.add(token);
      continue;
    }
    const target = TRON_BASE58_RE.test(token) && chosen?.family !== 'tron' ? tron?.chain_id ?? picked : picked;
    addresses.add(target === null || target === home ? parsed : remotePlace(target, parsed));
  }
  return { addresses: [...addresses], invalid: [...invalid] };
}
